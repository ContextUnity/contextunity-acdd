---
id: LN-005-rule-engine-and-heuristic-detection-rules
title: Lint rule engine and heuristic detection rules
doc_type: contract
status: completed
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
closure:
  status: completed
  closed_at: 2026-12-13T20:27:27.096Z
  target_base: dev
  target_base_commit: 53d60e6ba3ea38c5527fb4621f8a5a6f965397c5
  task_receipts:
    ast-pattern-combinators-and-rule-merge:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:ast-pattern-combinators-and-rule-merge.deliver
      gate_id: deliver
      worker_id: grok-deliver-ln005-w7
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 514bfe6f990b1ed83d890571ae97cadede0a459a
      committed_oid: 3f3c6d7690a76b1bb826b8d06b7bfb3ea401a3c6
      accepted_at: 2026-12-13T16:10:54.055Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    builtin-rule-eval-fixtures:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:builtin-rule-eval-fixtures.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w8
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 3b9c998d0a583302f7c2a41a5b7fe797e459f8fb
      committed_oid: 4db1547c781ccadc958c14800ec0c71e90f4c83e
      accepted_at: 2026-12-13T19:03:31.340Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    details-key-selector:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:details-key-selector.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w5
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 9e892bc99ab9f555d6270d0904ab9e9380e82a0f
      committed_oid: 3b753e731bf6d5326325bab1c6b11adb0c001f47
      accepted_at: 2026-12-13T10:32:48.106Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    error-text-match-rule:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:error-text-match-rule.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w2
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 140a3062e53491ded4e1a420316fbcf90480bf3d
      committed_oid: dac07088838aad1d6e044bc3fd26ee5ba9b49653
      accepted_at: 2026-12-13T05:38:58.462Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    language-hardcode-rule:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:language-hardcode-rule.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w3
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 429f8d1ac865a0b296caa7478338408cd4cdbb3a
      committed_oid: 5e4102e750356afac5fdb388b1aac47ff5a6535b
      accepted_at: 2026-12-13T07:32:36.116Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    rule-settings-layer:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:rule-settings-layer.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w0
      claim_revision: 1
      contract_revision: 1
      candidate_tree: 46bb41f8b1e251e04ad63d5925eca06c9c30752b
      committed_oid: 3a1c272a5a16412c96f943be33b73ac59700bcd5
      accepted_at: 2026-12-13T00:14:55.255Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    rule-sources-and-emitted-ids:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:rule-sources-and-emitted-ids.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w6
      claim_revision: 1
      contract_revision: 3
      candidate_tree: 039e2c73e5243dd66ba727e240d1a1b758b0c4c9
      committed_oid: 50759b24acde30523d91157115c795938736bf5b
      accepted_at: 2026-12-13T13:59:32.885Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    selector-facts-and-edge-kinds:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:selector-facts-and-edge-kinds.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w4
      claim_revision: 1
      contract_revision: 1
      candidate_tree: d5e5ff2bcd5939eb392a30164cf0c5434830e35a
      committed_oid: 146c6e5f1f277a5914c10d50931e854f39547cda
      accepted_at: 2026-12-13T09:09:01.442Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
    string-test-facts-and-classifier-rules:
      run_id: LN-005-rule-engine-a-20261212175752-3163376-1
      node_cursor: root:string-test-facts-and-classifier-rules.deliver
      gate_id: deliver
      worker_id: codex-deliver-ln005-w1
      claim_revision: 1
      contract_revision: 2
      candidate_tree: 9ad8ae98f383320c6e0e1c098a67438dc3886fd2
      committed_oid: 2d3ac202d5822079ff2fd848990b255d87ac1e2f
      accepted_at: 2026-12-13T03:38:29.356Z
      rollup:
        verified_invariants:
          applicable: []
          verified: []
  rollup:
    verified_invariants:
      applicable: []
      verified: []
    decisions:
    - |-
      LN-005 blueprint decision (architect opus-architect-ln005).

      Chain (sequential, one wave each; shared .acdd/lint, docs/, tests/ and db/lint scopes make parallel waves unsafe): W0 string-test-facts-and-classifier-rules (500) -> W1 language-hardcode-rule (400) -> W2 selectors-edge-kinds-and-sources (450) -> W3 ast-pattern-combinators-and-rule-merge (300) -> W4 builtin-rule-eval-fixtures (480).

      Owners:
      1. Profile knowledge (string-test call/operator forms, error-to-text conversions, error-binding forms, syntax tokens) is declared per profile in the declarative grammar table owned by crates/acdd-index/src/languages/ (SyntaxGrammarSpec), never in shared code. Grammar node kinds and keywords come from the loaded tree-sitter grammars; language ids from LanguageProfile::id. One vocabulary owner in languages/ answers 'which language + which knowledge kind' for a literal.
      2. Per-callable string-test facts are produced once in the single-pass extractor (ast/, next to the cognitive-complexity metric accumulator) and persisted as a typed per-node fact (models/ + typed_facts/ codec), not raw details JSON (ARCH-L2-NO-RAW-NODE-DETAILS-INDEX). Lint evaluators consume persisted facts; they never re-parse to rediscover string tests.
      3. Heuristic evaluators live in a new db/lint heuristics module and register through the embedded rule pack seam (embedded_universal_rules / evaluate_builtin_rules); their spec+examples live beside them so catalog/rules.rs does not grow past 1000 prod lines.
      4. Zone flag: a zone declaration in .acdd/lint/*.yaml accepts either the existing glob list or a mapping with globs and a language-agnostic flag; the core loader normalizes it into the unchanged zone map plus a set of language-agnostic zone names, so every existing zone consumer (inspect, search, shields, catalog, state validate, docs bridge) is unaffected.
      5. Language-hardcode evaluates at lint time over files in flagged zones only, through the canonical AST/parse owner in crates/acdd-index (ARCH-TREE-SITTER-CONFINED), one parse per file per run, the same source provider ast_pattern rules use (live vs in-memory eval).
      6. Selector predicates (node kind, visibility, test role, entrypoint category, details key) are closed core enums mirroring index wire tags (INV-CORE-LEAF forbids core->index); acdd-index owns a parity check that the mirrors equal EdgeKind/NodeKind wire names, and lint code names edge kinds through EdgeKind, not literals. Details-key predicates validate against the index detail-key registry when rules load and fail closed listing valid keys.
      7. ast_pattern combinators compose match results of the existing PreparedAstMatcher at the lint layer (any-of = union, not = exclusion, inside/has = node-range containment within the same file); the matcher engine keeps its match horizon, timeout, and strict-mode fail-closed behavior; no regex, no type-aware matching.
      8. One registry of built-in rules in db/lint (id constant, category, options with defaults+bounds, evaluator, eval capability). Catalog, live lint, eval, disabled_rules routing, and threshold overrides by rule id all consult it; the rule-id string branches in config/loader.rs, design_depth::evaluate_builtin_rules, eval.rs, and ArchitectureConfig::is_builtin_rule_enabled are removed. Core validates override/example shape only; unknown rule ids fail when the index resolves them against the registry, listing valid ids.

      Alternatives rejected:
      - Persisting every string literal at ingest for the hardcode rule: grows every index for one zone-scoped rule and cannot follow zone config changes without reindex; lint-time parse of flagged zones only is bounded and reuses the ast_pattern source path.
      - Moving EdgeKind/NodeKind into acdd-core so lint reuses them directly: ripples through the whole index model layer for a lint feature; mirrors + one parity check keep the crate DAG.
      - Changing ArchitectureConfig.zones to a richer type: touches ~8 consumers across host, state, and index; boundary normalization keeps them untouched.
      - Keeping threshold overrides in the combinator task (spec draft): would key overrides off option declarations that the W4 registry then re-owns; moved to W4 so one registry entry owns options, examples, and evaluator.
      - ast_pattern combinators inside search.rs: search.rs is 1338 prod lines; range-level composition at the lint layer needs no engine change.

      Global constraints: INV-SPLIT-ALONG-DOMAIN-SEAMS - arch.rs (1197), ast/search.rs (1338), ast/visitor.rs (1618), hygiene/dead_tails.rs (1187), languages/profile.rs (2396) must not end larger; new logic goes in new cohesive modules; core lint.rs (~950 prod) takes new types in crates/acdd-core/src/lint/. No Cargo.toml/workflow edits, no new dependencies, no allow.yaml entries.

      Spec amendments (synced): task scopes add crates/acdd-core/src/lint/ (W1-W3), models/+typed_facts/+website/ (W0), docs.rs (W2), src/format/lint.rs (W4, also added to owners); threshold overrides moved W3->W4; budgets W0 450->500, W1 350->400, W2 400->450, W3 450->300, W4 350->480.

      Owner questions (defaults chosen, reversible):
      Q1 Legacy complexity/design_depth threshold keys: default keeps them as spellings of the same registry options; setting one threshold both ways fails validation. Alternative: deprecate legacy keys (config migration).
      Q2 ARCH-NO-HARDCODED-LANG-* (error, 4 rules) overlap the new warn-level language-hardcode rule: default merges them into one any-of rule in W3 and keeps them until LS-006 turns the built-in rule to error with zero findings.
      Q3 src/format/lint.rs added to owners so the human catalog shows effective threshold values (AC-06).
    - 'Owner decision 2026-12-12 (replaces architect Q1-Q3 defaults): one shared lint settings layer for all rules. Every rule (built-in and repository YAML) declares its settings in the rule registry (name, type, default, bounds; plus common enable/severity). Repository config has exactly one place and one shape, keyed by rule id; one loader resolves and validates uniformly; unknown rule/option or out-of-bounds value fails validation with a hint. Existing complexity: (zones.yaml) and design_depth.yaml settings migrate into this layer with no aliases: old keys fail closed with a migration hint, CHANGELOG migration note. Catalog (CLI/MCP and human) shows effective values; lint eval reads the same layer. Q2: do not merge rules with different path scopes (per #1307 F3); ARCH-NO-HARDCODED-LANG-* stay separate at error until LS-006. Q3: src/format/lint.rs in owners approved.'
    - |-
      LN-005 blueprint decision round 2 (architect opus-architect-ln005-2). Supersedes #1306 where it conflicts; resolves #1307 F1-F4, #1308, and applies OWNER DECISION #1309.

      Chain (sequential; shared .acdd/lint, db/lint, docs, tests scopes): W0 rule-settings-layer (450) -> W1 string-test-facts-and-classifier-rules (450) -> W2 error-text-match-rule (280) -> W3 language-hardcode-rule (350) -> W4 selector-facts-and-edge-kinds (420) -> W5 rule-sources-and-emitted-ids (250) -> W6 ast-pattern-combinators-and-rule-merge (300) -> W7 builtin-rule-eval-fixtures (350).

      #1309 settings layer (W0, lands first so every heuristic rule declares its options through it):
      - Owner of declarations: acdd-core lint submodule (core_pure). Built-in rules form one closed id set; each declares category, common enabled/severity/invariant defaults, named options (type, default, bounds) and intra-rule constraints (error ceiling >= warn limit; cognitive ceiling >= effective limit). In core because acdd validate (acdd-state, INV-STATE-NO-INDEX) validates lint config only through the core loader; an index-only registry could not fail `acdd validate` closed.
      - One place/shape: a `settings:` mapping in .acdd/lint/*.yaml keyed by exact rule id; one rule id per lint file (conflict names both files).
      - One resolver in the core config loader resolves defaults+overrides against built-in declarations plus .acdd/lint repository rules (common settings only) and fails closed on unknown id/option, wrong type, out-of-bounds, with valid ids/options/bounds listed. acdd-rule block rules are configured in their block (loader cannot see indexed docs); a settings entry naming one fails with that hint.
      - Migration, no aliases: complexity:, design_depth:, top-level disabled_rules: and unused_public_api: are removed (ComplexityLimits/DesignDepthConfig deleted); each fails closed with a hint naming the settings: replacement; short-id/hyphen disabled spellings disappear. Opt-in rules (file_prod_lines_exceeded, unused_public_api) stay opt-in (declared disabled). No default threshold/severity changes. CHANGELOG migration note; repository .acdd/lint migrated (design_depth.yaml folded into settings).
      - Consumers read resolved values: syntax/design_depth/dead_tails evaluators, engine catalog, embedded pack, enforced_invariant_ids, analyze file_domains, catalog JSON + src/format/lint.rs render effective values and override source. The design-depth invariant default becomes the declared invariant default (#1147/#1149).
      - W7 index evaluator registry is keyed by the same closed id set with completeness by construction (no second id list).
      - Rejected: index-side registry + core shape-only validation (acdd validate cannot fail closed; two validation points); per-family blocks kept as spellings (dual path, owner rejected).

      Heuristic rule categories (#1308): syntax.text_classifier, syntax.error_text_match, duplicates.classifier_overlap, arch.language_hardcode; existing LintCategory values only, no --categories surface change. W0 budget concern addressed by splitting error-text-match into its own task (W2).

      F4: W1 introduces the single string-literal decoder in ast/ fed by profile-declared string-literal kinds (raw/byte/escaped decoded, interpolated templates excluded); W3 has ast/ in scope and consumes it via a declared shared_helper seam. W3 zones are a rule option (declared-zone list) in the settings layer instead of a zones.yaml flag: no zone schema change, zone consumers untouched; undeclared zone fails validation; docs.unused_arch_zone counts zones referenced from settings. AC-02/AC-03 amended accordingly.

      F1 (W4): test role and entrypoint category become closed enums owned by acdd-core and used directly by their index producers (languages/ profiles test_role, ast visitor, writer entrypoints, manifests projections, symbols test discovery, reader search) - no mirror, no parity check needed. Node and edge kinds keep the existing core mirror (LintEdgeKind extended to 34, plus a node-kind mirror) with one index-side parity test against EdgeKind/NodeKind wire names. Details keys stay owned by index models/details.rs, which gains a complete enumeration; details-key predicates are resolved by the index rule loader and fail closed listing valid keys on every lint surface (moving 591 NodeDetailKey references into core is out of proportion). W4 scope adds models/, languages/, ast/, db/symbols/, db/reader/search.rs. The host literal in src/state_bridge/code_domain/context.rs (test_case) is outside milestone owners; routed to AR-008 (canonical file/test roles).

      F2 (W5): single owner of rule-entry positions = a pure bounded structural scan in the core config module over YAML text: it locates the start line of each item of the top-level rules sequence by structure and binds it to parsed entries by ordinal, never by id text search; flow-style or unrecognized layouts fall back to the rules key line, then line 1 of the declaring file (never acdd.yaml:1). docs.rs acdd-rule blocks reuse the same function with the block's start-line offset. No new dependency, no YAML tree-sitter dependency (lang-yaml is optional). Rejected: index YAML profile (feature-gated, unavailable to the core loader).

      F3 (W6): merge criterion = identical from (path scope), severity and invariant; equivalence check per merged rule (findings on this repository and on former siblings' examples equal the union of former findings). ARCH-TEMPDIR-SINGLE-OWNER stays separate; ARCH-SCOPED-TEMPDIR-SINGLE-OWNER + -QUALIFIED merge with one exclusion list; ARCH-NO-HARDCODED-LANG-* stay separate at error until LS-006 (#1309 Q2). AC-05 amended.

      AC-04 now also carries the dead-edge-kind removal (moved from AC-06); AC-06 rewritten for the settings layer; new INV-ONE-LINT-SETTINGS-LAYER; INV-ONE-RULE-PER-INTENT scoped to same path scope. ROADMAP LN-005 entry updated (worktree, uncommitted).
    - 'Owner decision 2026-12-12 on #1311 G1: Option A. settings: addresses built-in rules only. Every repository rule (.acdd/lint YAML and acdd-rule doc blocks alike) is configured only in its own entry; a settings: key that is not a built-in rule id fails acdd validate with a hint. Option types, bounds, defaults and validation semantics are identical for all rules; each setting has exactly one place. G2-G5 per #1311 remediation.'
    - |-
      LN-005 blueprint decision round 3 (architect opus-architect-ln005-3). Supersedes #1310 where it conflicts; resolves #1311 G1-G5 and applies OWNER DECISION #1312.

      Chain (sequential): W0 rule-settings-layer (450) -> W1 string-test-facts-and-classifier-rules (450) -> W2 error-text-match-rule (280) -> W3 language-hardcode-rule (350) -> W4 selector-facts-and-edge-kinds (380) -> W5 details-key-selector (180, new) -> W6 rule-sources-and-emitted-ids (250) -> W7 ast-pattern-combinators-and-rule-merge (300) -> W8 builtin-rule-eval-fixtures (350).

      G1 / #1312 (Option A): settings: addresses the closed built-in id set only. Every repository rule - .acdd/lint entries and acdd-rule blocks alike, both ArchRuleSpec - is configured only in its own entry. The common settings (enabled, severity, invariant) are one core type with one validation, used as the value shape of a settings: entry and as the fields of a repository rule entry (ArchRuleSpec gains enabled, default true), so types, defaults, bounds and messages are identical for all rules and each knob has exactly one place. A settings: key that is not a built-in id (repository ids included) fails acdd validate and every lint config load with a hint listing built-in ids and stating repository rules are configured in their own entry. Repository-rule enabled=false is honored by every consumer that evaluates repository rules (catalog/load_all_rules, live lint, edit_pulse live rules, eval). The resolver no longer merges repository-rule settings; the dual path for .acdd/lint rules and the block-rule special case are gone. AC-06, INV-ONE-LINT-SETTINGS-LAYER, the spec settings section and W0 edge cases rewritten.

      G2: details keys move into the selector validation owner. Core selector module holds a closed details-key mirror (same pattern as LintEdgeKind and the node-kind mirror); index models/details.rs exposes a complete enumeration; the one index parity test asserts mirror == index for edge kinds, node kinds and details keys. ZoneSelector::validate then fails closed on unknown details keys in acdd validate, .acdd/lint loading and acdd-rule block parsing alike; no index-side second validator. Rejected: core owning names with NodeDetailKey defined from them (moves index storage vocabulary into core and touches ~110 files for no behavioral gain). Re-measured: W4 without details keys ~380; details-key predicate + mirror + enumeration + row loading ~180 -> split into W5 details-key-selector.

      G3: W0 adds crates/acdd-index/src/docs.rs to scope; is_rule_id_ref recognizes dotted ids from the namespaces of the core built-in declarations instead of its hand-written prefix list, so arch.language_hardcode and later ids are reference-checked. ARCH- prefix recognition for repository ids unchanged.

      G4: the single core position scan covers all three entry layouts: mapping with top-level rules: sequence (.acdd/lint files), root sequence and single root mapping (acdd-rule blocks; single mapping -> block start line). Added to W6 edge cases and verification.

      G5: AR-008 file-roles-and-test-spans now names the host test_role == "test_case" comparison in src/state_bridge/code_domain/context.rs (worktree edit, uncommitted, rides the planning commit). ROADMAP LN-005 entry aligned with #1312 (uncommitted).
    - 'Owner decisions 2026-12-12 on lint boundaries (design in coordinator scratchpad lint-boundaries-design.md): new milestone AR-010 (after LN-005, before AR-008) creates a contracts-only acdd-lint crate, one subsystem registry, lint as its own subsystem/domain (code.lint renamed, no aliases), lint rules out of the index identity, a lint Cargo feature; docs/state compile features later. For LN-005: W0 stays in acdd-core as built (AR-010 S4 moves it). W4/W5: use ONE vocabulary owner in acdd-core (acdd_core::contracts::facts) for edge kinds, node kinds, test roles and details keys used directly by index producers, instead of core mirrors plus parity tests. W6: the rule-position owner is a pure function in core lint, used by docs.rs, not owned by docs.rs.'
    - |-
      rule-settings-layer rearchitect (opus-rearchitect-ln005-w0) after #1325 architectural_drift. Spec amended + synced (a221fe07): W0 amendment block, edge cases, scope + owners gain crates/acdd-spec/src/discovery.rs and crates/acdd-spec/src/roadmap/discovery.rs; W6 budget 250->300, W8 350->400 with folded items. W0 budget stays ~450 (candidate +316 incl. inline tests).

      Diagnosis: the architecture of the candidate is sound (#1320). The drift is that W0's own seams were closed by matching symptoms (same error text, enabled filter only) instead of by one owner. No split needed; the corrections are small and stay in budget.

      #1325 mapping:
      1 roadmap dep status (reproduced: LS-005 status invalid in candidate roadmap JSON) -> (a) W0. Root cause: acdd-spec load_ws_adapter (the one checkout reader shared by roadmap graph, spec deps, state deps/syntax.rs, deps/external.rs) loads lint config of non-current checkouts. Fix at that single reader: lint-free (specs, state routing, linked workspaces only); strict lint stays on the current workspace's runtime load and acdd validate; delete the now-redundant sibling branch in roadmap/discovery.rs. No acdd-state edits needed. Extend existing sibling roadmap test to assert the active dependency status.
      2 ArchRuleSpec independent enabled/severity/invariant -> (a) W0 (#1313 "one core type with one validation"). CommonSettings is the one held representation, one decoder, one validator for settings entries, .acdd/lint rules and acdd-rule blocks; per-source defaults applied at resolution; flat YAML and unknown-field rejection kept (note: serde flatten does not combine with deny_unknown_fields - the builder must split common keys the way parse_settings already does, not flatten).
      3 eval fixtures -> (b) W8 with W0 interim documented. Eager fixture construction in rule loading and fixed-default fixtures predate W0 (dev rules.rs python_callable_with_score(28), design_depth thresholds configurable pre-W0). W8 text now requires: settings-aware or explicitly inapplicable embedded fixtures, materialization only at the eval seam (none in loading/catalog/enforced ids), same embedded set with and without DB, boundary rows (999/1000, guarded_types [Invoice], max_entries 17, min_external_fns 9). W0 only documents the interim limitation in configuration.md.
      4 pulse clone/reuse priority ignores severity -> (a) W0: priority from resolved severity through the existing severity_priority policy, default ordering unchanged; add severity row to the existing snapshot/RAM priority matrix.
      5 disabled_sources acdd.yaml:1 -> split. (a) W0: no placeholder provenance - .acdd/lint rules get no source until W6; docs say so. (b) W6: real declaring file:line incl. disable source, and one {id, source} disabled list (D4).
      6 mcp-tools.md field_leak row names removed keys -> (a) W0 docs fix (+ rg sweep, website in sync).

      Folded advisories: #1321 A1 / #1324 D5 (apply_builtin_settings second application point, disabled rules computed then dropped, missing default invariants on dead_tails/duplicates, hardcoded INV-DIFF-SCOPED-LINT) -> W8 text. #1321 A2 / #1324 D4 (panicking rule()/limit(), RULE_* literals, format!-built duplicates.<match_type> ids, RuleDecl.kind string) -> W6 text (typed handles). #1321 A3 / #1324 D1, D3 -> AR-010 (already in live-lint-config and lint-contract-crate texts). #1324 D2 (NON_RULE_KEYS duplicating docs lens/check ids) -> AR-010 lint-subsystem-and-provider; not yet named in AR-010 on dev, coordinator to add with the next planning commit. #1321 A4 -> final docs scan.

      W0 next build round to-do: (1) CommonSettings as the one held type/decoder/validator on ArchRuleSpec + RuleOverride; (2) pulse clone/reuse severity->priority; (3) lint-free load_ws_adapter + delete roadmap sibling branch + extend sibling roadmap test with active dependency status; (4) no fabricated source for .acdd/lint rules in disabled_sources/catalog + docs; (5) fix mcp-tools.md field_leak row, document interim embedded-eval limitation; (6) fast-forward task branch to run spec sync a221fe07 before claim; re-run duplicates/dead_tails/lint, live smokes for roadmap, pulse severity, and null/wrong-type rows across three sources.
    - 'OWNER DECISION 2026-12-13: LN-005 spec owners widened to src/state_bridge/docs_domain/invariants.rs and crates/acdd-spec/src/roadmap/graph.rs so #1329 F1-F3 are fixed at their owners with no shims: F1 single core enforced-set accessor (remove second derivation in collect_configured_enforced_ids), F2 delete Deref<Target=CommonSettings> shim, F3 delete load_checkout_adapter_for_roadmap and call load_ws_adapter directly. Also admit db/symbols/search/mod.rs into rule-settings-layer scope. Round 4 must also close #1328 (acdd.yaml:1 leaking into lint findings / duplicate-id / unmatched-selector messages; fix at the shared rule-source boundary). #1330 E1-E3 deferred to AR-010.'
    - |-
      LN-005 W0 (rule-settings-layer) supervisor unblock & round-4 remediation contract (neon-supervisor-ln005-w0, per OWNER DECISION #1333).

      Changes applied:
      - Amended docs/milestones/LN-005-rule-engine-and-heuristic-detection-rules.md in the run worktree:
        - owners: added src/state_bridge/docs_domain/invariants.rs and crates/acdd-spec/src/roadmap/graph.rs (crates/acdd-index/src/db/symbols/search/mod.rs already inside crates/acdd-index/src/).
        - task:rule-settings-layer scope: added src/state_bridge/docs_domain/invariants.rs, crates/acdd-spec/src/roadmap/graph.rs, and crates/acdd-index/src/db/symbols/search/mod.rs.
        - Added seam-level round-4 remediation contract and edge cases closing #1328 and #1329 F1-F3; budget unchanged at ~450 net prod LOC; #1330 E1-E3 recorded as deferred to AR-010.
      - Reopened task:rule-settings-layer:build (Ready, rev 4, attempt 0/3; review/impl_review/arch_review/deliver/rearchitect reset to Pending, attempt 0/3) and ran acdd sync -> run branch commit bb3cac27 (spec_digest 68db8a2d3493dacaccf225f5bd7a466cdf9ea636ad46702e80c6eb0f51b40c2b; 63 nodes updated).
      - Preserved uncommitted candidate in .worktrees/LN-005-rule-engine-and-heuristic-detecti-rule-settings-layer untouched (44 modified + 4 untracked files).

      Round-4 builder checklist (note: cumulative review_cycles is 2/3, so close every item cleanly before submit):
      0. Sync task branch before claim: in .worktrees/LN-005-rule-engine-and-heuristic-detecti-rule-settings-layer, run 'git merge --ff-only run/LN-005-rule-engine-and-heuristic-detecti' (moves task branch a221fe07 -> bb3cac27, updating only the spec file while preserving all 48 uncommitted candidate files), then claim task:rule-settings-layer:build.
      1. #1329 F1 (single core enforced-invariant accessor): add canonical enforced-invariant accessor on ArchRuleSpec in crates/acdd-core/src/lint.rs (None when !enabled(); else trimmed non-empty explicit invariant, else id if INV-*). Delegate both db/lint enforced-set/violation callers (delete rule_invariant_id) and src/state_bridge/docs_domain/invariants.rs::collect_configured_enforced_ids (delete duplicate loop) to it. Add a test row in the existing docs-context enforced-invariant test proving a disabled .acdd/lint rule is excluded on the no-DB path too.
      2. #1329 F2 (delete Deref shim): delete impl Deref<Target=CommonSettings> for ArchRuleSpec in crates/acdd-core/src/lint.rs (INV-NO-DEAD-CODE-SHIMS). Update callers in db/lint/catalog/rules.rs, db/lint/edit_pulse/rules.rs, src/state_bridge/docs_domain/invariants.rs, and crates/acdd-index/src/db/symbols/search/mod.rs to use explicit accessors or common directly.
      3. #1329 F3 (delete roadmap loader shim): delete load_checkout_adapter_for_roadmap in crates/acdd-spec/src/roadmap/discovery.rs (INV-NO-DEAD-CODE-SHIMS). Call load_ws_adapter(checkout) directly in discovery.rs and crates/acdd-spec/src/roadmap/graph.rs, collapsing graph.rs's redundant non-current/external match arms.
      4. #1328 (shared rule-source boundary): eliminate fabricated acdd.yaml:1 at the shared RuleSource / LoadedRule boundary in db/lint/ so .acdd/lint rules and zones carry an absent location until W6 (rule-sources-and-emitted-ids). Propagate absent location uniformly across catalog entries, arch.rs and docs_lint.rs findings (omit rule_source when unrecorded), docs.duplicate_rule_id messages, UNMATCHED_RULE_SELECTOR validation warnings, and docs.unused_arch_zone diagnostics (location-free lint-configuration wording instead of acdd.yaml), keeping recorded acdd-rule Markdown path:line intact. Add a matrix row covering a .acdd/lint rule finding and declaration diagnostic with no acdd.yaml:1.
      5. Guardrails & verification: do not widen scope or take #1330 E1-E3 (deferred to AR-010); keep arch.rs <= 1197 LOC; stay within ~450 net prod LOC; verify zero duplicates/dead_tails/lint errors, strict Clippy, scoped tests (incl. no-DB docs-context enforced-invariant and YAML rule-source matrices), docs check, validate, website build --check, and live smoke checks before acdd verify + submit.
    - |-
      string-test-facts-and-classifier-rules rearchitect (neon-rearchitect-ln005-w1) after #1340/#1341 architectural_drift. Spec amended + synced (dfd2816e, spec_digest 933b1550a44c99a491ca8f7032bd9177b092b476140b3ffe6e705bf0ff2de093, 56 nodes updated).

      Decision: Re-size W1 honestly to ~750 net prod LOC (from ~450) as one vertical-slice task rather than splitting mid-run.
      Why:
      1. Adding a new task mid-run fails acdd sync with PRE_TASK_ARTIFACT_STALE (blueprint_synthesis already recorded its tasks: fan-out artifact and W0 already delivered; reopening root blueprint_synthesis is out of scope for task rearchitect).
      2. #1341 A5 audited zero feature scope creep (+613 net prod LOC with only ~55-65 avoidable bloat) and confirmed that completing all 4 layers without shortcuts (profile specs + compiled IDs ~160, reusable canonical literal decoder + zero-alloc CallableMetricsTracker ~175, native NodeSemanticEntry + typed_facts/binary.rs codecs ~105, acdd-core settings + LintIndexData single-load + shared is_generated_path + heuristics + multi-lang eval fixtures ~300) honestly needs ~720-750 net prod LOC, within MEM-001 rule: seam-only-blueprints-and-realistic-budgets (~600-1,000 prod LOC for AST/codec tasks).
      3. One vertical slice preserves end-to-end producer+consumer verification, keeps the 30-file W1 candidate worktree directly reusable in place, and keeps W2 (error-text-match-rule) and W3 (language-hardcode-rule) DAG seams intact.

      Seam-level remediation contract for W1 next build (preserve sound parts of candidate: acdd-core RuleDecl entries, catalog/fixtures.rs extraction, spec_category using RuleDecl::find closing #1337 (1)):
      0. Sync task branch before claim: in .worktrees/LN-005-rule-engine-and-heuristic-detecti-string-test-facts-and-classifier-rules, run 'git merge --ff-only run/LN-005-rule-engine-and-heuristic-detecti' (3a1c272a -> dfd2816e, spec-only update preserving all 30 candidate files).
      1. Typed persistence & single-load (#1340 F1, #1341 A1): store bounded StringTests natively on NodeSemanticEntry (Node.native_semantic) — zero extraction-path json!(), zero db/schema.rs, db/writer/, or out-of-scope Node literal churn; encode/decode natively in typed_facts/binary.rs (both untabled and string-tabled paths, bumping LOCAL_FACTS_BINARY_MAGIC and INDEX_SEMANTICS_VERSION; update tests/incremental/ magic check); project at boundaries via NavigationDetails and NodeDetailsDto; project eval fixtures in db/lint/eval.rs via NavigationDetails; load workspace production string-test facts once per lint run on LintIndexData (shared across Syntax & Duplicates, no Value DOM, no duplicate SQL LIKE scans).
      2. Split literal vs string-test profile declarations & canonical decoder (#1340 F2, #1341 A2): split StringLiteralSpec (usable without string-test calls for W3 language-hardcode-rule, covering raw/byte kinds or prefix rules incl. Rust byte_string_literal/raw_byte_string_literal and Python r/b prefixes) from StringTestSpec (calls, operators, optional match/switch arm forms); expose one pub(crate) canonical AST literal decoder handling regular, raw, byte (UTF-8 validated, rejecting invalid bytes like b"\xff"), standard + hex/Unicode escapes, and empty literals (Some("")), keeping empty/length admission in string-test collection; route Rust unquote_rust_string through this canonical decoder and delete the parallel inline unquoter.
      3. Hot-path & visitor.rs <= 0 (#1340 F5, #1341 A3): compile string-literal and string-test kind/field names into numeric u16 IDs / CompiledSyntaxKind bitflags; scan children in an allocation-free cursor pass; encapsulate string-test collection and publication inside CallableMetricsTracker so ast/visitor.rs net change is <= 0.
      4. Generated-path owner & overlap correctness (#1340 F3-F4, #1341 A4): hoist is_generated_path from design_depth/mod.rs into db/lint/types.rs and share it; require distinct literal set cardinality >= min_literal_tests for duplicates.classifier_overlap; use owning module identity from indexed containment (file-path fallback when no module ancestor); preserve probe-vs-workspace pairing under scoped/--changed lint; bound pair generation without dropping exact/high-overlap pairs in popular buckets (>32).
      5. Multi-language proof & nits (#1340 F6, #1341): remove heuristics/ids.rs micro-file and collect_duplicate_family bloat; ship failing AND non-finding (pass/skip) embedded examples in >= 2 languages for both rules; cover Rust/Python/TypeScript AC-01 positives, negatives, and edges via all-category live lint in tests/query_context and extraction+codec round-trip in tests/languages; update docs/architecture/indexing.md, docs/reference/languages.md, configuration.md (fix double-comma nit), mcp-tools.md, skills/acdd, and website.
    - '{"approved_max_net_loc":750,"reason":"Rearchitect #1342 (synced dfd2816e): W1 spans 4 layers with zero scope creep (#1341 A5); adding a split task mid-run fails PRE_TASK_ARTIFACT_STALE without reopening completed root blueprint_synthesis; 750 fits MEM-001 AST/codec band (~600-1000) and preserves vertical-slice proof and W2/W3 seams."}'
    - 'W1 round-2 build: measured net LOC escalation (not a budget override request). Measured production Rust (crates/**/*.rs minus db/writer/cache/tests.rs, all lines incl. docs/blank) = +1142/-169 = 973 net vs approved 750 (#1343), +223. Breakdown: profile literal/test declarations + compiled StringRole/field ids ~231 (grammar.rs +160, rust/python string_tests.rs +30/+30, typescript +37, wiring +3, minus deleted inline Rust unquoter -29 counted separately); canonical decoder + collector + tracker publication ~221 (string_literal.rs +95, string_tests.rs +84, fingerprints.rs +55 incl. CallableMetrics publish moved out of visitor, visitor.rs -15, ast/mod +2); native typed persistence ~68 (models/string_tests +39, semantic.rs +20 NodeSemanticEntry.string_tests + DTO, types.rs +5 NavigationDetails/version, binary.rs +2, keys +2); lint ~453 (heuristics/mod.rs +198, examples.rs +124 three-language fail/pass/skip fixtures 18 total, types.rs +102 LintIndexData single-load CTE + StringTestFact + hoisted is_generated_path, catalog fixtures extraction net +19, design_depth -10/+2, lint mod +8, eval +1, acdd-core settings +9). Already removed: ids.rs micro-file, collect_duplicate_family, duplicate LintViolation constructor (reuses design_depth::common::push_violation, now category from RuleDecl), round-1 for_each_prod_node_with_detail_key visibility change. Remaining overage is the mandated scope (3 profiles x literal+test+arm declarations, compiled roles, multi-language fixtures, module-identity CTE, bounded partner reporting); further cuts would need line packing or dropping AC edge cases. Owner: accept 973 or direct which mandated item to defer.'
    - 'Budget escalation (engine measure): submit --action pass returned GATE_VERIFICATION_FAILED: production net LOC delta +796 vs approved_max_net_loc 750 (#1343). (#1344 raw line count incl. comments/blank was 973.) acdd verify passed (exit 0, code.lint passed); clippy --workspace -D warnings clean; tests: acdd-index lib 102, languages 272, query_context 77, mcp 189, core 110, linker 97, commitment_integrity 12 all pass; lint eval 56/56 incl. 18 heuristic fixtures; /tmp/contextunity-test-* 8==8. Requesting numeric decision {"approved_max_net_loc": 800} from architect/coordinator; overage is the mandated three-profile literal/test/arm declarations and multi-language fixtures (breakdown in #1344). Candidate left uncommitted in task worktree awaiting decision.'
    - '{"approved_max_net_loc":800,"reason":"Audited W1 diff (+796 engine net prod LOC vs 750 in #1343, +46): zero clones, dead_tails, or new lint warnings; visitor.rs -15, rust/mod.rs -29, catalog/rules.rs -49, typed_facts/binary.rs +2. Overage is honest mandated scope (compiled StringRole/profile specs grammar.rs +160 & TS/JS +37, canonical decoder +95, LintIndexData module-owner CTE +102, heuristics evaluators +198, 18 three-language eval fixtures +124) with no removable bloat."}'
    - '{"approved_max_net_loc":1100,"reason":"Supervisor decision (owner-delegated) for W1 round 3 after #1348/#1349. True production count binds: candidate 7b055cb9 has +973 prod Rust LOC (+1142/-169) + +6 admitted docs/website = +979 true engine net LOC (183 prod Rust LOC across 4 string_tests.rs modules were silently excluded by budget::is_test_path -> reported +796). Audited all 30 prod files: zero clones, dead_tails, or scope creep; visitor.rs -15, rust/mod.rs -29, catalog/rules.rs -49, design_depth/mod.rs -10; trimming to 800 would force line-packing or dropping mandated multi-profile/multi-lang AC coverage. Requiring rename of the 4 production string_tests.rs modules (models/string_test_facts.rs, ast/string_test_facts.rs, languages/{rust,python}/string_forms.rs) so compute_scoped_prod_net_loc and review_signals count them truthfully without waiting on AR-008. 1100 covers the true +979 baseline plus ~+60-110 net LOC for R2-1..R2-4 correctness fixes with tight headroom."}'
    - |-
      Supervisor round-3 routing & remediation checklist for string-test-facts-and-classifier-rules (neon-supervisor-ln005-w1).

      Routing decision: Reopen build (round 3) — NOT rearchitect. Arch review round 2 passed (#1349) confirming all #1342 architectural seams (native NodeSemanticEntry + binary codecs, LintIndexData single load + module-owner CTE, hoisted is_generated_path, compiled StringRole/u16 IDs, canonical decoder, visitor.rs -15). #1348 R2-1..R2-4 are localized correctness/algorithm/bounds defects inside those approved owners; R2-5 is a budget-accounting dispute resolved via supervisor numeric decision (approved_max_net_loc=1100 binding on true production count). Preserve the existing candidate diff in the task worktree — do not discard or rearchitect.

      Mandatory round-3 builder checklist:
      1. Rename the 4 production *_tests.rs modules (#1348 R2-5; engine is_test_path bug routed separately to AR-008, do NOT touch crates/acdd-state):
         - crates/acdd-index/src/models/string_tests.rs -> crates/acdd-index/src/models/string_test_facts.rs
         - crates/acdd-index/src/ast/string_tests.rs -> crates/acdd-index/src/ast/string_test_facts.rs
         - crates/acdd-index/src/languages/rust/string_tests.rs -> crates/acdd-index/src/languages/rust/string_forms.rs
         - crates/acdd-index/src/languages/python/string_tests.rs -> crates/acdd-index/src/languages/python/string_forms.rs
         Keep the wire detail key ('string_tests'), Rust type names (StringTests/StringTest/StringTestForm), and rule IDs unchanged. This makes compute_scoped_prod_net_loc and review_signals count all 4 production modules truthfully under the 1100 ceiling.
      2. Canonical AST literal decoder (#1348 R2-1, crates/acdd-index/src/ast/string_literal.rs + declarative StringLiteralSpec flags if needed — zero language-name checks in ast/):
         - Support Rust braced Unicode escapes with underscores (\u{1_F600}) and Rust escaped-newline continuation stripping leading horizontal ASCII whitespace (without stripping indentation in Python line continuations).
         - Support Python octal escapes (\ooo, 1-3 octal digits) in byte and regular strings: reject invalid UTF-8 byte literals like b"\377" (None) and decode valid UTF-8 octal bytes like b"\303\251" ('é').
         - Decode standard \b and \f (and \v where standard) instead of leaving them verbatim.
         - Decode TS/JS UTF-16 surrogate pairs (\uD83D\uDE00 -> U+1F600).
         - Keep Rust unquote_rust_string on this single decoder and length/empty admission in the collector. Extend tests/languages.rs extraction matrix with all valid/invalid escape cases.
      3. Fact collector operand pairing & comment skipping (#1348 R2-2, crates/acdd-index/src/ast/string_test_facts.rs):
         - Replace the double children(node) scan in comparison_test with a single allocation-free child pass skipping comment/extra nodes, pairing each declared StringRole::Operator strictly with its immediately adjacent operands, and recording all matching literal comparisons in a chain ("a" < p == q -> 0 facts; p == "one" == q == "two" -> both 'one' and 'two').
         - In call_test (and arm_test pattern unwrap), take the first non-comment/non-extra named child instead of raw named_child(0) so comments before the first argument do not drop facts in Rust, Python, or TS.
         - Cover both false-positive/multi-fact chains and leading comments in tests/languages.rs and tests/query_context/selector_ergonomics.rs.
      4. Overlap candidate bounding & ratio ranking (#1348 R2-3, crates/acdd-index/src/db/lint/heuristics/mod.rs):
         - Eliminate quadratic N*(N-1)/2 scoring when many classifiers share a popular literal (index exact distinct literal sets directly in O(N) so 100% matches are never lost, and bound non-exact candidate generation/scanning via rarest-literal-first / prefix filtering or an explicit candidate cap so popular single-literal buckets do not blow up when pairs do not qualify).
         - Rank qualifying partners deterministically by overlap ratio descending (common / smaller via exact integer cross-multiplication, zero float inaccuracy), tie-breaking by Reverse(common) then other, so a 3-of-3 (100%) match outranks 4-of-5 (80%) matches under MAX_PARTNERS=8 saturation.
         - Extend saturation/ranking tests in tests/query_context/selector_ergonomics.rs (mixed 3-of-3 vs >8 4-of-5 partners and popular-literal scaling).
      5. Single-owner min_literal_tests upper bound (#1348 R2-4, crates/acdd-core/src/lint/settings.rs & crates/acdd-index/src/models/string_test_facts.rs):
         - Export one canonical MAX_STORED_STRING_TESTS: usize = 32 constant in acdd-core, apply it as OptionDecl::max on duplicates.classifier_overlap.min_literal_tests, and reference it from StringTests::MAX_STORED (keep syntax.text_classifier.min_literal_tests unbounded above 32 since it evaluates true count).
         - Add tests proving config validation rejects duplicates.classifier_overlap.min_literal_tests: 33 and accepts 32 with live overlap matching at the 32-literal boundary.
      6. Final-cycle discipline (review_cycles 2/3): preserve visitor.rs <= 0 net lines, zero clones/dead_tails, and do not worsen #1349 non-blocking advisories. Run scoped Clippy, tests, acdd lint eval, acdd lint --changed --categories all, duplicates, dead_tails, acdd docs check, and acdd verify before submitting.
    - 'W1 round-3 rebuttal on #1348 R2-1 (Rust \u{1_F600}): the pinned tree-sitter-rust grammar does not tokenize underscore-separated braced Unicode escapes; its escape_sequence token only admits u\{[0-9a-fA-F]+\}. Live parse of ''p == "\u{1_F600}" || ...'' yields (binary_expression left: (identifier) (ERROR (UNEXPECTED ''_'')) right: (identifier)), i.e. no string_literal node reaches the decoder at all. Fixing it would need a parallel lexer or a grammar bump (Cargo.toml is protected), both out of scope, so no decoder change can recover the fact. The other R2-1 cases are fixed at ast/string_literal.rs through declarative StringLiteralSpec flags (octal_escapes for Python, continuation_skips_indent for Rust): braced \u{1F600}, Rust continuation indent skipping (Python keeps indentation), Python octal (b"\377" -> None, b"\303\251" -> e-acute, "\101" -> A), \b/\f/\v, TS surrogate pairs (\uD83D\uDE00 -> U+1F600, lone \uDE00 -> None). Each case has a row in tests/languages.rs string_test_facts_extract_decode_and_round_trip_per_profile.'
    - '{"approved_max_net_loc":1220,"reason":"Supervisor decision (owner-delegated) for W1 final round 4 after #1357/#1359. Candidate aec83230 stands at +1093 prod Rust + +6 admitted docs/website = +1099 true engine net LOC (1 line under #1353 1100 cap), with arch_review passed twice (#1349, #1359) and zero clones/dead_tails. Closing the 3 remaining real defects in #1357 (R2-1 declarative bell/surrogate/identity/bytes-unicode/hexdigit-guard in ast/string_literal.rs + 3 profiles ~+24-30 LOC; R2-2 mixed-form comparison chain state in ast/string_test_facts.rs ~+4-8 LOC; R2-3 callable-level O(N*MAX_PARTNERS) bounded member selection + exact unlisted count in db/lint/heuristics/mod.rs ~+45-75 LOC) honestly requires ~+75-110 net prod LOC without line-packing or lowering correctness. 1220 provides +121 LOC tight headroom over +1099."}'
    - |-
      Supervisor round-4 routing & closed builder checklist for string-test-facts-and-classifier-rules (neon-supervisor-ln005-w1-b; owner-delegated).

      Convergence & routing decision: Reopen build for a FINAL focused round 4 — NOT rearchitect. Arch review passed in both round 2 (#1349) and round 3 (#1359) confirming all architectural seams; impl_review narrowed from 6 findings (R1) -> 5 (R2) -> 3 concrete localized defects (R3, #1357) while closing R2-4, R2-5, comment-skipping, false-positive chains, ratio ranking, and set-level prefix filtering. Preserve the uncommitted candidate diff in /home/oleksii/ContextUnity/contextunity-acdd/.worktrees/LN-005-rule-engine-and-heuristic-detecti-string-test-facts-and-classifier-rules in place — do NOT discard, reset, or rearchitect. Numeric budget raised to approved_max_net_loc=1220 (#1362; current candidate is +1099 engine net LOC). Note: review_cycles is 3/3 (INV-CUMULATIVE-REVIEW-LOOP), so round 4 must pass cleanly on the first submission.

      Closed mandatory checklist for round-4 builder (fix ONLY these items + tests; zero speculative refactors):
      1. Canonical AST literal decoder closed escape contract (#1357 R2-1 + #1359 (1),(2)):
         - Files: crates/acdd-index/src/languages/types/grammar.rs (StringLiteralSpec), crates/acdd-index/src/languages/{rust,python}/string_forms.rs, crates/acdd-index/src/languages/typescript/grammar.rs, crates/acdd-index/src/ast/string_literal.rs (zero language-name checks in ast/).
         - Add declarative profile flags on StringLiteralSpec:
           * bell_escape: true for Python (\a -> U+0007); false for Rust and TS/JS.
           * utf16_surrogates: true for TS/JS (join \uD800..\uDBFF + \uDC00..\uDFFF -> supplementary scalar; reject lone/unpaired surrogates as None); false for Rust and Python (single scalar via char::from_u32 so Python "\uD83D\uDE00" returns None rather than falsely joining into U+1F600, since surrogate code points are not UTF-8 scalars).
           * identity_unknown_escapes: true for TS/JS (drop backslash on unknown escapes: "\q" -> "q", "\a" -> "a"); false for Rust and Python (preserve backslash verbatim: "\q" -> "\\q", "\\a" -> "\\a").
         - Guard \u and \U escapes with !bytes so byte literals (e.g. Python b"\u0041") keep them verbatim rather than decoding as Unicode scalars.
         - Restore strict ASCII hex digit validation in hex_digits (#1359 (2): reject empty or any non-is_ascii_hexdigit byte so \x+1 and \u{+41} return None).
         - Tests (tests/languages.rs::string_test_facts_extract_decode_and_round_trip_per_profile):
           * Replace literal "😀" in esc.ts (line 170) with the actual escaped surrogate pair "\uD83D\uDE00" (#1357 R2-1, #1359 (1)).
           * Cover TS identity escape "\q" -> "q" (same as plain "q"), Python "\a" -> "\u{7}", Python "\\a" -> "\\a", Python "\uD83D\uDE00" -> None (absent), Python b"\u0041" -> "\\u0041", and signed/invalid hex rejection (\x+1 / \u{+41} -> None).
      2. Mixed-form chained comparisons (#1357 R2-2):
         - File: crates/acdd-index/src/ast/string_test_facts.rs (comparison_tests).
         - In the existing single allocation-free child pass, track the last recorded StringTestForm alongside left instead of clearing left=None unconditionally when recording a right-side literal, so a literal shared by two DIFFERENT declared forms emits both facts in either order while a literal between two SAME-form operators is not double-counted for that form and still allows a subsequent right-side literal to record.
         - Cover both p == "one" in group and p in "one" == group in BOTH tests/languages.rs (asserting Equals+"one" and Contains+"one") AND tests/query_context/selector_ergonomics.rs (paired with a 3rd test like startswith("two") triggering the default 3-test syntax.text_classifier finding), while preserving "a" < p == q -> 0 facts, p == "one" == q == "two" -> 2 facts, p == "x" == "y" -> 2 facts, and leading-comment cases.
      3. Bounded callable-level overlap selection (#1357 R2-3):
         - File: crates/acdd-index/src/db/lint/heuristics/mod.rs (LiteralIndex / partners / collect_classifier_overlaps).
         - Eliminate the O(N^2) member-scan cross-product across both exact/identical literal sets and non-exact qualifying sets, including same-module exclusion: score/rank the <= MAX_CANDIDATES + 1 qualifying candidate sets by (ratio desc, common desc) first, and select at most MAX_PARTNERS eligible distinct-module members per probe in bounded time per set (O(1)/O(log N) skipping of same-module runs and in_scope && member <= probe members, plus exact O(1)/O(log N) eligible counts for the "; K more overlapping callables not listed" suffix — never scanning or sorting all N members of a set per probe).
         - Preserve exact-match priority (100% sets never dropped), deterministic ratio ranking (exact integer cross-multiplication, tie-break Reverse(common) then other asc), scoped pairing against unchanged workspace modules, same-module exclusion, and MAX_PARTNERS=8 output format.
         - Prove bounded work STRUCTURALLY (no wall-clock asserts per repo.tests): add a structural unit test (put in a #[cfg(test)] mod tests / heuristics/tests.rs so compute_scoped_prod_net_loc stays focused on prod code) proving member inspection count on an identical-set multi-module + same-module workload (e.g. >= 66 callables, >= 33 in one module) stays bounded in O(N * MAX_PARTNERS) rather than O(N^2), AND extend tests/query_context/selector_ergonomics.rs to assert the multi-probe identical-set saturation (e.g. 66 callables across two 33-callable modules -> 264 capped findings with exact unlisted counts) alongside existing ratio-ranking tests.
      4. Preservation, explicit non-goals & verification:
         - Do NOT touch Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**, or crates/acdd-state. Do NOT implement out-of-contract escape features deferred to W3/future (Rust \u{1_F600}, Python \N{...}, Python implicit concat, JS legacy octal/\0<digit>/CRLF continuations, tagged templates), W8 eval fixtures, or #1349 refactors (do not worsen models/types.rs::NavigationDetails::serialize cc=32 or typed_facts/binary.rs 1017 LOC).
         - Keep visitor.rs <= 0 net lines, budget <= 1220 (#1362), zero clones/dead_tails/phantom_tested/dangling_calls.
         - Run scoped Clippy (-D warnings), scoped tests (acdd-index --lib, languages, query_context, mcp, commitment_integrity), acdd lint eval, acdd lint --changed --categories all, duplicates, dead_tails, acdd docs check, and acdd verify before submitting build.
    - |-
      Supervisor round-4 CLOSED ACCEPTANCE LIST for string-test-facts-and-classifier-rules reviewers (impl_review & arch_review; neon-supervisor-ln005-w1-b, owner-delegated; binds alongside #1362 and #1363).

      Authority & review mode: review_cycles is at 3/3 (INV-CUMULATIVE-REVIEW-LOOP). All W1 architectural seams, typed-facts persistence/codecs, single-load LintIndexData, settings/catalog/R2-4 MAX_STORED=32, 4 renamed production modules, and multi-language eval/live-lint foundations already passed in #1349, #1357, and #1359. Round-4 reviews MUST audit strictly against the closed acceptance list below (plus non-regression on previously verified W1 deliverables and hygiene) rather than conducting open-ended discovery against full language escape grammars.

      Closed blocking acceptance criteria for Round 4:
      1. Canonical AST literal decoder (#1357 R2-1 + #1359 (1),(2)) — CLOSED ESCAPE CONTRACT:
         - Declarative profile flags on StringLiteralSpec (zero language-name checks in ast/ or db/lint/):
           * Standard single-char escapes: \n, \t, \r, \b, \f, \v, \0, \\, quotes, plus \a -> U+0007 ONLY when bell_escape=true (Python).
           * Line continuations: \<newline> (stripping leading indentation ONLY when continuation_skips_indent=true, i.e., Rust; preserving indent in Python/TS).
           * Numeric/Unicode escapes: \xNN (byte in byte literals, char otherwise); \ooo (1-3 octal digits when octal_escapes=true, byte in byte literals with UTF-8 validation so b"\377" -> None and b"\303\251" -> "é", char otherwise); \u / \U only when !bytes (so Python b"\u0041" stays verbatim "\\u0041"); strict is_ascii_hexdigit() validation rejecting empty or signed inputs (\x+1, \u{+41} -> None); UTF-16 surrogate pair joining (\uD800..\uDBFF + \uDC00..\uDFFF -> scalar; lone surrogate -> None) ONLY when utf16_surrogates=true (TS/JS), and single-scalar char::from_u32 when utf16_surrogates=false (Rust, Python — so Python "\uD83D\uDE00" returns None rather than U+1F600).
           * Unknown escapes: strip backslash when identity_unknown_escapes=true (TS/JS: "\q" -> "q", "\a" -> "a"); preserve verbatim backslash when false (Rust, Python: "\q" -> "\\q", "\\a" -> "\\a").
           * Raw prefixes verbatim; byte prefixes UTF-8 validated; interpolations -> None; empty literal -> Some("") with empty/length admission kept in ast/string_test_facts.rs; Rust unquote_rust_string stays delegated to this decoder.
         - Regression matrix (tests/languages.rs): esc.ts uses actual escaped "\uD83D\uDE00" (not literal "😀") and covers TS "\q" -> "q", Python "\a" -> "\u{7}", "\\a" -> "\\a", "\uD83D\uDE00" -> None, b"\u0041" -> "\\u0041", and invalid/signed hex rejection.
      2. Mixed-form comparison chains (#1357 R2-2):
         - Single allocation-free child pass in ast/string_test_facts.rs::comparison_tests retains last recorded form on left so p == "one" in group and p in "one" == group both record (Equals, "one") and (Contains, "one"), while same-form chains (p == "x" == "y", p == "one" == q == "two") avoid double-counting and preserve all operands, and "a" < p == q emits 0 facts.
         - Covered in both tests/languages.rs and tests/query_context/selector_ergonomics.rs (default 3-test syntax.text_classifier finding in both operator orders).
      3. Bounded callable-level overlap selection (#1357 R2-3):
         - LiteralIndex::partners / collect_classifier_overlaps eliminates O(N^2) member scanning across both identical/exact sets and non-exact qualifying sets, including same-module exclusion, bounding per-probe member work to O(MAX_PARTNERS) per qualifying set while preserving exact-match priority, deterministic ratio ranking (exact integer cross-multiplication), scoped pairing against unchanged modules, and exact unlisted partner counts.
         - Proven structurally (no wall-clock asserts) across multi-probe identical-set + same-module clusters (including the 66-callable / 33-per-module scenario) in unit tests and live lint matrix.
      4. Budget, scope & hygiene:
         - True engine production net LOC <= 1220 (#1362); admitted scope only; protected manifests/workflows untouched; visitor.rs <= 0 net lines; zero >=5-line symbol clones, dead_tails, phantom_tested, dangling_calls; scoped Clippy (-D warnings), tests, lint eval, changed-file lint (0 errors), docs check, and commitment_integrity green; #1349/#1359 (3) advisories not worsened.

      Explicitly OUT OF W1 CONTRACT / DEFERRED (MUST NOT block Round-4 pass; record any new observation under topic=deferred):
      - Full-grammar escape corners outside the closed contract above: Rust \u{1_F600} (blocked by pinned tree-sitter-rust 0.21.2, #1356/#1358 -> future grammar bump); Python \N{NAME} named escapes, Python implicit adjacent string concatenation, JS/TS legacy octal / \0<digit> / tagged-template String.raw / CRLF \r\n line continuations -> deferred to W3 (language-hardcode-rule, which reuses ast/string_literal.rs and owns ast/ + languages/) only if live hardcode matching hits a concrete defect.
      - Settings-aware embedded eval fixtures & no-DB acdd lint eval -> owned by W8 (builtin-rule-eval-fixtures, milestone spec & #1358).
      - models/types.rs::NavigationDetails::serialize (cc=32) & typed_facts/binary.rs (1,017 prod LOC) -> non-blocking advisories routed to W2 (error-text-match-rule) / future typed_facts work (#1349, #1359 (3)).
      - Engine budget::is_test_path _tests.rs bug -> routed to AR-008 (#1352).
    - '{"approved_max_net_loc":340,"reason":"Audited W2 diff (+325 engine net prod LOC: 324 Rust + 1 doc vs 280 blueprint, +45): zero clones, dead_tails, or lint errors; ast/visitor.rs and languages/profile.rs untouched, models/types.rs -1, typed_facts/binary.rs +0. Overage is honest mandated scope matching W1 compiled-ID standards (grammar.rs ErrorTextSpec/CompiledErrorText +82, 3 profile declarations +50, ast/error_text.rs +89, ast/string_test_facts.rs+syntax.rs+wiring +41, heuristics+report_callables+9 multi-lang fixtures +55, models/settings/docs +8) with no removable bloat."}'
    - '{"approved_max_net_loc":410,"reason":"Audited W2 R2 diff vs 2d3ac202: +379 prod Rust + 1 doc + 17 inline #[cfg(test)] in languages/mod.rs (counted by path-based budget check) = +397 engine-measured net LOC (+72 over R1 +325; R2 prod delta +55: string_test_facts.rs +47 for deferred matching/chained-op merge/arm_subject, grammar.rs +13 for anonymous_kind + arm_subject, 3 profiles +3, error_text.rs -8). Zero clones, dead_tails, or lint errors; ceiling files untouched/shrunk. Overage is honest R1 finding closure (#1376 W2-1..W2-4, #1378 A1, #1379) with no removable bloat; 410 covers engine +397 plus minor polish (field_leak warn at string_test_facts.rs:71, stale arm note in docs/reference/mcp-tools.md:388)."}'
    - |-
      LN-005 W2 (error-text-match-rule) supervisor unblock & closed round-3 review acceptance contract (neon-supervisor-ln005-w2).

      Round-3 delta review (#1385 uncommitted tree in .worktrees/LN-005-rule-engine-and-heuristic-detecti-error-text-match-rule vs round-2 candidate ec4aba6d):
      - #1381 W2-R2-1 fix is sound at the root cause: ErrorTextSpec::groups is profile-declared (parenthesized_expression in Rust/Python/TS-JS) and compiled fail-closed to u16 kind IDs; error_text::ungroup iteratively strips declared grouping at the shared rendered_name boundary for receiver, member object, and conversion argument across calls, comparisons, and arms; arm_test's ad-hoc single-level wrapper unwrap is removed (also closing #1383 note 1); docs/reference/languages.md is updated in-place.
      - #1381 W2-R2-2 fix is sound at the root cause: comparison_tests tracks handled operator form independently of Option<usize> admission ordinal and receive accepts Option<usize>, restoring W1 parity for rejected empty/oversized middle literals while preserving same-form two-receiver error-text mark merging.
      - Engine-measured scoped prod net LOC is +409 (408 crates incl. 17 inline cfg(test) lines in languages/mod.rs + 1 docs/reference/mcp-tools.md; heuristics/tests.rs excluded by is_test_path) <= 410 (#1380). No additional budget headroom is needed; #1380 (410) remains governing.
      - Action: Reopening task:error-text-match-rule:build so the round-3 builder can claim, verify, and submit the existing uncommitted task worktree.

      Closed acceptance list for round-3 reviewers (task:error-text-match-rule:review.impl_review and task:error-text-match-rule:review.arch_review):
      1. #1381 W2-R2-1 closure: profile-declared transparent grouping stripped iteratively at the shared rendered_name boundary across calls, comparisons, and match/switch arms (preserving undeclared-method negatives and avoiding arbitrary first-child unwraps), with regression rows covering nested grouping in match/switch and grouped call/comparison receivers (b.rs, b.py, b.ts, c.js).
      2. #1381 W2-R2-2 closure: rejected empty or oversized (>64-char) middle literals in comparison chains do not skip the following admissible literal while preserving same-form two-receiver error-text mark merging, with empty and 78-char middle-literal regression rows asserting surviving literals and exact ordinary count (esc.py).
      3. No regression of previously accepted behavior (round-2 #1376/#1378 fixes, W1 string-test/classifier facts, eval examples, docs/website checks, strict Clippy, commitment_integrity, zero clones >=5 lines / dead_tails / lint errors).
      4. Budget and scope: scoped prod net LOC <= 410 (#1380), admitted write scope only, protected paths and allow.yaml untouched.

      Deferral rule: Newly discovered adjacent edge cases outside the closed acceptance list above MUST be recorded in a non-blocking deferred note routed to W8 (builtin-rule-eval-fixtures) rather than blocking review, unless they are wrong facts caused by the same root cause as #1381 (grouping unwrapping or comparison-chain middle-literal handling). Prior deferred items (#1382, #1383 notes 2-3) remain non-blocking.
    - '{"approved_max_net_loc":425,"reason":"Supervisor decision (owner-delegated, neon-supervisor-ln005-w2-b) for W2 round 4 closing #1389 W2-R3-1. Candidate 08f38a83 stands at +409 engine-measured scoped prod net LOC (408 crates incl. 17 inline cfg(test) lines in languages/mod.rs + 1 docs/reference/mcp-tools.md) vs #1380 cap 410 (1 line of headroom). Fixing comparison_tests admission-gated chain pairing cleanly in crates/acdd-index/src/ast/string_test_facts.rs (and simplifying receive back to usize) without line-packing may add ~+0 to +10 net prod LOC after rustfmt; exhaustive matrix expansion in tests/languages.rs and tests/query_context/selector_ergonomics.rs is excluded by is_test_path. 425 provides +16 tight headroom over +409 (1.52x of 280 blueprint budget) strictly for #1389 closure."}'
    - |-
      Supervisor round-4 routing & closed builder checklist for error-text-match-rule (neon-supervisor-ln005-w2-b; owner-delegated; binds with budget decision #1392).

      Routing & preservation:
      - Reopen build for a FINAL focused round 4 — NOT rearchitect. arch_review passed in round 3 (#1390), and impl_review (#1389) narrowed to one localized wrong-fact defect (W2-R3-1) inside #1386 item 2. Do NOT defer #1389.
      - Preserve the uncommitted candidate in /home/oleksii/ContextUnity/contextunity-acdd/.worktrees/LN-005-rule-engine-and-heuristic-detecti-error-text-match-rule in place — do NOT reset, discard, or rearchitect.
      - Numeric budget ceiling raised to 425 (#1392; current candidate is +409 engine-measured scoped prod net LOC; tests/ is excluded). Note: review_cycles is 3/3 (cumulative across reopen), so round 4 must pass cleanly on the first submission.

      Root-cause diagnosis (#1389 W2-R3-1, crates/acdd-index/src/ast/string_test_facts.rs::comparison_tests):
      - decode_string_literal succeeds on inadmissible literals ("" and > MAX_LITERAL_CHARS = 64), whereas admission is enforced in StringTestCollector::record -> Option<usize>.
      - comparison_tests branches on decode success for the left operand before checking the right operand. When the left operand is a decodable-but-inadmissible literal, the if-branch runs, record returns None, and the else-if skips the right operand — dropping an admissible right literal whenever the rejected left literal was not bypassed by a same-form predecessor (form changes like `p != "" in "empty-kept"` / `p != 78L in "long-kept"`, preceding left-literal admission like `"before" != "" == "after"`, or 2-operand `"" == "r"`).

      Root-cause contract the fix MUST satisfy (crates/acdd-index/src/ast/string_test_facts.rs):
      1. Per-operator immediate pairing independent of neighbour admission: in one allocation-free child pass skipping AST extras (!child.is_extra()), each declared comparison operator op_i (StringRole::Operator(form)) pairs strictly with its own immediate non-extra left operand L and right operand R, for every declared operator form (Equals, Contains, and any future declared form). Undeclared operators (<, <=, >, >=, is, is not) emit no facts and carry no pairing state across themselves.
      2. Admission-gated operand selection (single SSOT in StringTestCollector::record): an inadmissible literal ("" or >64 chars) or undecodable literal on either side is never recorded, never blocks examining the other immediate operand of op_i, and never attaches or leaks an error-text mark.
      3. Exact per-operator state transitions for (L, form, R):
         - Same-form shared admitted middle literal (L was admitted as op_{i-1} right operand under the same StringTestForm with stored ordinal: usize): do not emit a duplicate (form, L); merge R as a second tested-string receiver onto that ordinal; still examine R so an admissible literal R records (form, R, receiver=None) and becomes the remembered (form, ordinal_R) for op_{i+1}.
         - Otherwise (first declared op, after undeclared op, after form change F1 != F2, after op_{i-1} admitted its own left literal instead of L, or when L was rejected/non-literal):
           * If L decodes to an ADMISSIBLE literal, record (form, L, receiver=R) and do NOT mark R as recorded for op_{i+1}.
           * Else if R decodes to an ADMISSIBLE literal, record (form, R, receiver=L) and remember R as (form, ordinal_R) for op_{i+1}.
           * Else record nothing and carry no recorded state into op_{i+1}.
      4. Simplify StringTestCollector::receive back to taking ordinal: usize directly (only admitted literals carry an ordinal, so rejected empty/oversized literals never call error_text::rendered_name — closing #1390 note 1 at net <=0 LOC). Keep zero language-name checks and single SSOT admission (MAX_LITERAL_CHARS = 64).

      Exhaustive regression table the builder MUST add (in tests/languages.rs, pure in-memory extract_typed, table-driven, keeping each callable well below MAX_STORED_STRING_TESTS = 32 so tests.tests never truncates, asserting exact (form, literal) sequence AND tests.count == expected.len()):
      A. Full 48-cell Python chain matrix — 4 operator-form transitions × 3 middle kinds × 4 outer literal placements (let LONG = 78-char "L" literal):
         - Transitions:
           1. Eq->Eq (`!= ... ==`)
           2. Cont->Cont (`in ... not in`)
           3. Eq->Cont (`!= ... in`)
           4. Cont->Eq (`in ... ==`)
         - Middle kinds: admitted `"m"`, empty `""`, oversized `LONG`
         - Outer placements & exact expected (form, literal) list (count):
           * Eq->Eq, admitted `"m"`:
             - `p != "m" == q` -> [(Eq,"m")] (1)
             - `p != "m" == "r"` -> [(Eq,"m"), (Eq,"r")] (2)
             - `"l" != "m" == q` -> [(Eq,"l"), (Eq,"m")] (2)
             - `"l" != "m" == "r"` -> [(Eq,"l"), (Eq,"m")] (2)
           * Eq->Eq, empty `""` or oversized `LONG`:
             - `p != MID == q` -> [] (0)
             - `p != MID == "r"` -> [(Eq,"r")] (1)
             - `"l" != MID == q` -> [(Eq,"l")] (1)
             - `"l" != MID == "r"` -> [(Eq,"l"), (Eq,"r")] (2)
           * Cont->Cont, admitted `"m"`:
             - `p in "m" not in q` -> [(Cont,"m")] (1)
             - `p in "m" not in "r"` -> [(Cont,"m"), (Cont,"r")] (2)
             - `"l" in "m" not in q` -> [(Cont,"l"), (Cont,"m")] (2)
             - `"l" in "m" not in "r"` -> [(Cont,"l"), (Cont,"m")] (2)
           * Cont->Cont, empty `""` or oversized `LONG`:
             - `p in MID not in q` -> [] (0)
             - `p in MID not in "r"` -> [(Cont,"r")] (1)
             - `"l" in MID not in q` -> [(Cont,"l")] (1)
             - `"l" in MID not in "r"` -> [(Cont,"l"), (Cont,"r")] (2)
           * Eq->Cont, admitted `"m"`:
             - `p != "m" in q` -> [(Eq,"m"), (Cont,"m")] (2)
             - `p != "m" in "r"` -> [(Eq,"m"), (Cont,"m")] (2)
             - `"l" != "m" in q` -> [(Eq,"l"), (Cont,"m")] (2)
             - `"l" != "m" in "r"` -> [(Eq,"l"), (Cont,"m")] (2)
           * Eq->Cont, empty `""` or oversized `LONG`:
             - `p != MID in q` -> [] (0)
             - `p != MID in "r"` -> [(Cont,"r")] (1)
             - `"l" != MID in q` -> [(Eq,"l")] (1)
             - `"l" != MID in "r"` -> [(Eq,"l"), (Cont,"r")] (2)
           * Cont->Eq, admitted `"m"`:
             - `p in "m" == q` -> [(Cont,"m"), (Eq,"m")] (2)
             - `p in "m" == "r"` -> [(Cont,"m"), (Eq,"m")] (2)
             - `"l" in "m" == q` -> [(Cont,"l"), (Eq,"m")] (2)
             - `"l" in "m" == "r"` -> [(Cont,"l"), (Eq,"m")] (2)
           * Cont->Eq, empty `""` or oversized `LONG`:
             - `p in MID == q` -> [] (0)
             - `p in MID == "r"` -> [(Eq,"r")] (1)
             - `"l" in MID == q` -> [(Cont,"l")] (1)
             - `"l" in MID == "r"` -> [(Cont,"l"), (Eq,"r")] (2)
      B. 2-operand rejected-side boundary (8 rows): `"" == "r"`, `LONG == "r"`, `"" in "r"`, `LONG in "r"` -> [(Eq/Cont,"r")] (1); `"l" == ""`, `"l" == LONG`, `"l" in ""`, `"l" in LONG` -> [(Eq/Cont,"l")] (1).
      C. Error-text chain marks (in string_test_error_text_marks_declared_conversions_of_bound_errors_per_profile, b.py):
         - `normal in "h" in str(err)` -> [("h", true)] (same-form Contains two-receiver merge)
         - `normal == "i" in str(err)` -> [("i", false), ("i", true)] (form-change receiver isolation)
         - `normal != "" in str(err)` -> [] (rejected middle emits no fact/mark)
         - `str(err) != "" == "j"` -> [("j", false)] (error receiver does not leak across rejected middle)
         - `"k" != "" == str(err)` -> [("k", false)] (error receiver after rejected middle does not mark left)
         - `"" == "m" == str(err)` -> [("m", true)] (rejected left does not block admitting "m" and merging str(err))
      D. Live syntax.text_classifier check: add compact Python regression callables in tests/query_context/selector_ergonomics.rs (or verify inside the existing heuristic_classifier_rules_live_lint_matrix) covering `#1389` live cases (`p != "" in "empty-kept"`, `p != LONG not in "long-kept"`, `"before" != "" == "after"`, `"before" != LONG == "after"`, each reaching the default 3-test threshold).

      Non-goals & verification:
      - Fix ONLY #1389 (crates/acdd-index/src/ast/string_test_facts.rs + tests above). Do NOT touch Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**, or unrelated deferred items (#1382, #1383 notes 2-3, #1388, #1390 notes 2-3).
      - Keep scoped prod net LOC <= 425 (#1392), zero >=5-line clones, zero dead_tails/phantom_tested/dangling_calls, zero lint errors.
      - Run scoped Clippy (-D warnings), scoped tests (acdd-index --lib, languages, query_context, mcp, commitment_integrity), acdd lint eval --rule syntax.error_text_match, acdd lint --changed --categories all, duplicates, dead_tails, acdd docs check, ./website/build.sh --check, and acdd verify before submitting build.
    - |-
      Supervisor round-4 CLOSED ACCEPTANCE NOTE for error-text-match-rule reviewers (impl_review & arch_review; neon-supervisor-ln005-w2-b, owner-delegated; binds alongside #1392 and #1393).

      Authority & review scope:
      - review_cycles is 3/3 (cumulative across reopen). arch_review passed in round 3 (#1390), and impl_review passed #1386 items 1, 3, and 4 (including parenthesized receivers #1381 W2-R2-1, #1376/#1378, eval 9/9, docs/website, and hygiene), isolating a single remaining defect: #1389 W2-R3-1.
      - Round-4 reviewers MUST audit STRICTLY against ONLY #1389 closure plus no regression (and budget/scope/hygiene below) — do NOT re-open previously accepted items or conduct open-ended discovery.

      Closed blocking acceptance list for round 4:
      1. #1389 (W2-R3-1) closure at the root cause (crates/acdd-index/src/ast/string_test_facts.rs):
         - comparison_tests pairs each declared comparison operator strictly with its own immediate left and right non-extra operands, independent of whether any neighbouring literal was admitted, across every declared operator form, in one allocation-free child pass with zero language-name checks.
         - Left-operand consumption is gated on literal admission (single SSOT in StringTestCollector::record: non-empty and <= MAX_LITERAL_CHARS = 64), never raw decode_string_literal success.
         - Same-form shared admitted middle literals are recorded once and merge tested-string receivers from both adjacent operators while still admitting a following right literal; form changes, post-left-admission middles, rejected empty/oversized middles, and 2-operand rejected-left comparisons never drop an admissible operand and never leak error-text marks.
         - StringTestCollector::receive takes ordinal: usize directly (rejected literals never invoke error_text::rendered_name, closing #1390 note 1).
         - Exhaustive regression table (#1393 A–D) is present and passing: all 48 Python chain cells (4 operator-form transitions × admitted/empty/oversized middle × neither/right/left/both outer literal placements) with exact (form, literal) list and tests.count, 8 two-operand rejected-side rows, 6 error-text chain rows in b.py, and live syntax.text_classifier verification covering the #1389 cases (`p != "" in "empty-kept"`, `p != 78L not in "long-kept"`, `"before" != "" == "after"`, `"before" != 78L == "after"`).
      2. No regression:
         - Previously accepted W1/W2 behavior remains intact (parenthesized receiver ungrouping #1381 W2-R2-1 across Rust/Python/TS/JS calls/comparisons/arms, #1376/#1378 fixes, W1 classifier & duplicate-classifier rules, acdd lint eval --rule syntax.error_text_match 9/9, docs check, validate, ./website/build.sh --check, scoped strict Clippy -D warnings, scoped tests, commitment_integrity, zero /tmp/contextunity-test-* leaks).
         - Zero >=5-line symbol clones, zero dead_tails / phantom_tested / dangling_calls, zero lint errors.
      3. Budget & scope:
         - Engine-measured scoped production net LOC <= 425 (#1392); admitted write scope only; Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**, and allow.yaml untouched.

      Explicit deferral rule (MUST NOT block round-4 pass):
      - Prior deferred items (#1382, #1383 notes 2-3, #1388 grouped conversion callees, #1390 notes 2-3) remain non-blocking.
      - Any newly noticed adjacent edge case outside #1389 + regression MUST be logged as a non-blocking `deferred` note routed to W8 (builtin-rule-eval-fixtures) or future polish rather than rejecting round 4.
    - '{"approved_max_net_loc":600,"reason":"Supervisor decision (owner-delegated, neon-supervisor-ln005-w3) for W3 language-hardcode-rule round 2 after #1400/#1401. Round-1 candidate stands at +346 engine-measured net prod LOC vs 350 blueprint cap (only 4 lines headroom), with overall architecture/seams sound (#1401: zero clones/dead_tails/lint errors). Closing all six root-cause engineering groups cleanly at seam level without line-packing honestly requires ~+160..234 net prod LOC: G1+G3 StringLiteralSpec/CompiledSyntaxGrammar declarative doc-statement/doc-attribute/group/concat/raw-template specs + parse-error skip + non-literal profile gate (~+75..110), G2 OnceLock vocabulary + all-extension distinct-grammar TSX coverage (~+12..18), G3 canonical decoder concat/String.raw/CRLF continuations (~+25..35), G4 optional LintViolation.column identity + sort tiebreak across db/lint (~+17..19), G5 persisted architecture validate_zones at read_policy_from_value + resolve_architecture + empty known_zones formatting (~+5..7), G6 preloaded IndexedFile.digest + VerifiedSourceCache::read_with_digest + request.rule_ids short-circuit (~+24..37), and docs sync (~+2..8), totaling ~506..580. Setting 600 provides ~20 LOC rustfmt headroom over the high end while keeping round 2 tightly bounded."}'
    - |-
      Supervisor round-2 closed builder checklist for language-hardcode-rule (neon-supervisor-ln005-w3; owner-delegated; binds alongside budget #1403 and deferred triage #1404).

      Preservation, budget & scope:
      - Keep the uncommitted round-1 candidate in /home/oleksii/ContextUnity/contextunity-acdd/.worktrees/LN-005-rule-engine-and-heuristic-detecti-language-hardcode-rule in place — do NOT reset, discard, or rearchitect (#1401 confirmed overall seams are sound).
      - Approved budget: approved_max_net_loc=600 (#1403; round 1 measured +346). Keep new tests in tests/ (or heuristics/tests.rs), not inline #[cfg(test)] inside production modules.
      - Scope: extend scope ONLY for crates/acdd-index/src/db/source.rs via `acdd extend-scope task:language-hardcode-rule --path crates/acdd-index/src/db/source.rs --reason "Expose VerifiedSourceCache::read_with_digest to eliminate N+1 per-file digest SQL queries (#1400 W3-6)"` (inside spec owners, zero open-task conflict). Do NOT touch crates/acdd-core/src/lint.rs (TASK_SCOPE_CONFLICT with W4/W7/W8), Cargo.toml, crates/*/Cargo.toml, .acdd/workflows/**, or .acdd/lint/allow.yaml.

      Closed mandatory checklist for round 2 (fix ONLY G1-G7 below + tests + reconciled docs; zero speculative refactors):

      G1. Profile-declared doc exclusions, parse-error skip & non-literal profile gate (#1400 W3-1, #1401 F1, #1401 F3):
      - Delete the blind `parent.byte_range() == node.byte_range()` heuristic in crates/acdd-index/src/ast/literals.rs.
      - Declare doc-string exclusions and transparent grouping on StringLiteralSpec (crates/acdd-index/src/languages/types/grammar.rs), validated fail-closed and compiled into CompiledSyntaxGrammar (zero language-name checks in ast/ or db/lint/):
        * Doc-statement wrapper kinds (Python: `expression_statement`; Rust/TS: empty) + transparent grouping kinds (e.g. `parenthesized_expression`): skip a doc-statement subtree when its sole non-extra named child (after iteratively unwrapping single-child declared grouping nodes) is a declared literal or concatenated-literal node — skipping Python module/class/function/attribute docstrings, parenthesized docstrings `("...")`, and concatenated docstrings while preserving `match_pattern`, `case_pattern`, `literal_type`, tuple statements, assignments, and expressions.
        * Doc-attribute kinds + names (Rust: `attribute` named `"doc"`; Python/TS: empty): skip a declared doc-attribute subtree when its attribute name matches, excluding outer `#[doc = "..."]`, inner `#![doc = "..."]`, raw `#[doc = r"..."]`, and `#[doc(...)]` while preserving non-doc attributes (e.g. `#[cfg(feature = "rust")]`).
      - In ast/literals.rs::for_each_string_literal, return Ok(()) immediately when `tree.root_node().has_error()` is true (do not report on recovered parse-error trees).
      - In db/lint/heuristics/language_hardcode.rs, require `profile.syntax_grammar_spec().is_some_and(|s| s.string_literals.is_some())` BEFORE reading source from disk (zero I/O/hashing on json/yaml/toml/html/css/sh/proto/vue), and propagate real Err via `?` instead of `let _ =`.
      - Tests (tests/query_context/selector_ergonomics.rs): add rows proving Rust single-literal match arm (`"function_item" =>`), Rust or-pattern, Python `case "function_definition":`, TypeScript `type K = "function_item"` (`literal_type`), and non-doc attributes are reported; Rust `#[doc = "function_item"]` / `#![doc = "function_item"]` and Python parenthesized docstring `("function_definition")` are skipped; malformed-syntax file is skipped without aborting (while `syntax.parse` still reports it).

      G2. Multi-grammar TSX coverage & per-process cached vocabulary (#1400 W3-2, #1401 F2):
      - In crates/acdd-index/src/languages/vocabulary.rs, iterate ALL `profile.extensions()` (never indexing `[0]` unchecked) and deduplicate distinct `tree_sitter::Language` values per profile so multi-grammar profiles (TypeScript `.ts` + `.tsx`) enumerate every loaded grammar's visible named kinds (NodeKind) and visible identifier-like anonymous kinds (Keyword) alongside language id and declared `syntax_tokens`.
      - Expose a `OnceLock<Vocabulary>`-backed canonical accessor (e.g. `vocabulary::loaded() -> &'static Vocabulary`) built once per process from `crate::languages::profiles()`, and borrow it in language_hardcode.rs (no per-call rebuild).
      - Tests: prove `"jsx_element"` / `"jsx_self_closing_element"` attribute to `typescript` (as well as `javascript`) and keep the compiled-out grammar negative control.

      G3. Canonical string-literal decoder extensions under CLOSED contract (#1400 W3-3, #1365):
      - Extend StringLiteralSpec / CompiledSyntaxGrammar, crates/acdd-index/src/ast/string_literal.rs, and ast/literals.rs with zero language-name checks in ast/:
        1. Python implicit adjacent string concatenation: declare `concat` kind (Python: `concatenated_string`; Rust/TS: None) compiled into StringRole. In `decode_string_literal`, fold child Literal fragments of a Concat node into one output buffer before UTF-8 validation (skipping comment extras; returning None if any fragment is interpolated/undecodable or mixes byte vs non-byte fragments). In `for_each_string_literal`, visit Concat as a single literal at its start position without descending into child fragments (`"def" "initely"` -> `"definitely"`, 0 findings; `"function_" "definition"` -> `"function_definition"`, 1 finding; `f"{x}" "def"` -> skipped).
        2. JS/TS `String.raw` tagged-template context: declaratively specify the standard raw template tag (`call_expression` with member callee `String.raw` applied to `template_string` in TS/JS specs) so `decode_string_literal` treats its `template_string` as `raw = true` (`String.raw`\u0064ef`` -> `"\\u0064ef"`, 0 findings; `String.raw`class`` -> `"class"`, 1 finding; `String.raw`a${x}`` -> None; untagged `` `\u0064ef` `` -> `"def"`, 1 finding).
        3. CRLF (`\r\n`) line continuations: in `unescape_into`, handle `\\\r\n` identically to `\\\n` across all profiles (honoring `continuation_skips_indent` for Rust and preserving indent for Python/TS/JS).
      - Do NOT implement deferred items (#1404): Python `\N{NAME}`, JS Annex B sloppy-mode legacy octal (`\144`, `\0<digit>`), arbitrary custom JS template tags, or pinned-grammar Rust `\u{1_F600}`.
      - Tests (tests/languages.rs + tests/query_context/selector_ergonomics.rs): cover positive & negative pairs for Python adjacent concat (including bytes and interpolated concat), JS/TS `String.raw` vs untagged template, and CRLF continuations.

      G4. Per-occurrence finding identity on the same line (#1400 W3-4):
      - Pass 1-based `(line, column, text)` from ast/literals.rs::for_each_string_literal.
      - Add `#[serde(skip_serializing_if = "Option::is_none")] pub column: Option<usize>` to `LintViolation` (crates/acdd-index/src/db/lint/types.rs), defaulting `None` for all existing rules so existing JSON/human output and `allow.rs` line-independent keys stay untouched.
      - Set `column: Some(col)` on `arch.language_hardcode` findings and add `column` tiebreak right after `line` in `run_lint_with_diff`'s sort order before `violations.dedup()` (crates/acdd-index/src/db/lint/mod.rs). Keep one finding per occurrence aggregating all ordered `(knowledge, language)` matches.
      - Tests: assert `("fn", "fn")` on one line emits exactly 2 findings in left-to-right column order, each with ordered vocabulary matches.

      G5. Persisted architecture declared-zone validation (#1400 W3-5):
      - Call `validate_zones(&arch.zone_names())?` at BOTH persisted architecture trust boundaries inside W3 scope: `crates/acdd-core/src/config/loader.rs::read_policy_from_value` and `crates/acdd-index/src/db/lint/catalog/rules.rs::resolve_architecture` (matching `architecture_from_lint_yaml`; do NOT touch `crates/acdd-core/src/lint.rs` and do NOT add dead wrapper shims — consolidation into `ArchitectureConfig::validate()` is routed to W4 in #1404).
      - Format empty `known` zones in `RuleSettings::validate_zones` as `"(none)"` instead of a trailing space (#1402 #1).
      - Tests: cover persisted `read_policy_from_value` and SQLite `resolve_architecture` for both a declared-zone round trip and an undeclared-zone fail-closed rejection listing declared zones.

      G6. Zero N+1 digest SQL & explicit `--rule` short-circuit (#1400 W3-6):
      - Preload `files.digest` inside `LintIndexData::load_base` (`SELECT path, language, is_test, digest FROM files ORDER BY path`) on `IndexedFile`.
      - Expose `VerifiedSourceCache::read_with_digest(&mut self, conn, root, path, expected_digest)` in `crates/acdd-index/src/db/source.rs` (after `extend-scope`) sharing confinement, linked-workspace, adapter cache, and SHA-256 verification (with `read()` delegating to `read_with_digest()`). Route `ArchSourceProvider::read_source` through the preloaded digest on `Disk` while keeping `InMemory` eval reading strictly from its map (optionally sharing one `VerifiedSourceCache` across `evaluate_arch_rules` and `collect_heuristic_violations` in `db/lint/mod.rs`).
      - Pass `request.rule_ids` into `collect_heuristic_violations` (`db/lint/mod.rs` -> `heuristics/mod.rs`) and skip any heuristic rule excluded by a non-empty `request.rule_ids` BEFORE file I/O, AST parsing, or SQL loads.
      - Tests (structural/behavioral, no wall-clock asserts): prove (a) explicit unrelated `--rule` skips `arch.language_hardcode` without disk reads/digest checks, (b) `arch.language_hardcode` fails closed on a post-index modified disk file via preloaded digest, and (c) `read_with_digest` verifies without querying the `files` table.

      G7. AC-03 baseline receipt & doc sync (#1401 F4):
      - Reconcile wording in `docs/architecture/indexing.md`, `docs/reference/languages.md`, and `docs/reference/mcp-tools.md` (and `website/` if needed) to match profile-declared doc exclusions, concatenated/`String.raw`/CRLF decoding, and per-occurrence reporting (explicitly note deferred `\N{NAME}` and JS Annex B legacy octal boundaries as out of contract if concise; `docs/architecture/modularity.md` cross-reference is optional/non-blocking per #1404).
      - After rebuilding the task worktree binary and refreshing the index on this repository, run live all-category lint and post a blackboard `notes` receipt listing the exact measured per-rule x zone finding counts (workspace total and `shared_indexer` zone) for ALL FOUR heuristic rules (`syntax.text_classifier`, `syntax.error_text_match`, `duplicates.classifier_overlap`, `arch.language_hardcode`), the compiled Cargo feature set, and confirmation that `.acdd/lint/allow.yaml` is unchanged.
      - Verify: scoped Clippy (`-D warnings`), scoped tests (`acdd-core`, `acdd-index --lib`, `core`, `languages`, `query_context`, `mcp`, `commitment_integrity`), `acdd lint eval --rule arch.language_hardcode`, `acdd lint --changed --categories all`, `duplicates` & `dead_tails` (0 findings), `acdd docs check`, `acdd validate`, `./website/build.sh --check`, `/tmp/contextunity-test-*` BEFORE == AFTER, and `acdd verify` before `acdd submit`.
    - |-
      Supervisor round-2 CLOSED ACCEPTANCE LIST for language-hardcode-rule reviewers (impl_review & arch_review; neon-supervisor-ln005-w3; owner-delegated; binds alongside budget #1403, deferred triage #1404, and builder checklist #1405).

      Authority & review mode:
      - Round-1 overall architecture and seams already passed inspection (#1401: single vocabulary owner, W1 decoder reuse, OptionKind::Zones in acdd-core settings, docs.unused_arch_zone wiring, shared_indexer zone without allow.yaml, RUST_SPEC extraction, zero clones/dead_tails/lint errors).
      - Round-2 reviewers MUST reject ONLY if (a) a listed acceptance criterion G1-G7 below is not met, (b) a previously accepted W3/W1/W2 behavior regresses, (c) budget/scope/hygiene fails, or (d) a new wrong fact stems from the SAME root causes as G1-G6.
      - Any newly discovered adjacent edge case outside G1-G7 (not a wrong fact of the same root causes G1-G6 and not a regression) MUST be logged as a non-blocking `deferred` note routed to W8 (`task:builtin-rule-eval-fixtures`) rather than rejecting round 2.

      Closed blocking acceptance criteria for round 2:
      1. G1 — Profile-declared doc exclusions, parse-error skip & non-literal gate (#1400 W3-1, #1401 F1/F3):
         - Blind `parent.byte_range() == node.byte_range()` heuristic is deleted from `ast/literals.rs`.
         - Doc-statement wrappers (Python `expression_statement`, unwrapping declared transparent `groups` and supporting `concat`) and doc attributes (Rust `attribute` named `"doc"`) are declared on `StringLiteralSpec` and compiled fail-closed into `CompiledSyntaxGrammar` (zero language-name checks in `ast/` or `db/lint/`).
         - Rust single-literal match arm (`"function_item" =>`), Rust or-pattern, Python `case "function_definition":`, TypeScript `type K = "function_item"` (`literal_type`), and non-doc attributes are reported; Rust `#[doc = "..."]` / `#![doc = "..."]` and Python docstrings (including parenthesized `("...")` and concatenated docstrings) are skipped.
         - `for_each_string_literal` returns `Ok(())` immediately when `tree.root_node().has_error()` is true (no findings on recovered parse-error trees).
         - `language_hardcode.rs` checks `profile.syntax_grammar_spec().is_some_and(|s| s.string_literals.is_some())` BEFORE `sources.read_source()` and propagates real errors via `?`. Regression rows cover these cases.
      2. G2 — Multi-grammar TSX coverage & per-process cached vocabulary (#1400 W3-2, #1401 F2):
         - `languages/vocabulary.rs` iterates all `profile.extensions()` without unchecked `[0]` indexing, deduplicates distinct `tree_sitter::Language` values per profile (covering TS + TSX), preserves visible-named vs identifier-like-anonymous classification and declared `syntax_tokens`, and exposes a `OnceLock<Vocabulary>`-backed accessor borrowed by `language_hardcode.rs`.
         - Regression tests cover TSX attribution under `typescript` (`"jsx_element"` / `"jsx_self_closing_element"`) and the compiled-out grammar negative control.
      3. G3 — Closed canonical decoder contract (#1400 W3-3, #1365):
         - Profile-declared Python `concatenated_string` folds fragments as one literal in `decode_string_literal` (before UTF-8 validation; skipping comment extras; returning `None` on interpolated/undecodable/mixed byte+non-byte fragments) and `for_each_string_literal` visits `Concat` once without descending (`"def" "initely"` -> 0 findings, `"function_" "definition"` -> 1 finding, `f"{x}" "def"` -> skipped).
         - Profile-declared TS/JS `String.raw` tagged-template context decodes its `template_string` as raw (`String.raw`\u0064ef`` -> 0 findings, `String.raw`class`` -> 1 finding, untagged `` `\u0064ef` `` -> 1 finding).
         - CRLF `\\\r\n` continuations decode identically to `\\\n` across Rust, Python, and TS/JS (honoring `continuation_skips_indent`).
         - Zero language-name checks in `ast/`; positive & negative rows proven in `tests/languages.rs` and `tests/query_context/selector_ergonomics.rs`.
      4. G4 — Per-occurrence finding identity on the same line (#1400 W3-4):
         - `for_each_string_literal` yields 1-based `(line, column, text)`, `LintViolation` carries optional `#[serde(skip_serializing_if = "Option::is_none")] pub column: Option<usize>` (`None` for all existing rules; `allow.rs` suppression keys untouched), `run_lint_with_diff` sorts by `column` before `violations.dedup()`, and `("fn", "fn")` on one line emits exactly 2 ordered findings while multi-match single literals still emit 1 aggregated finding.
      5. G5 — Persisted architecture declared-zone validation (#1400 W3-5):
         - `validate_zones(&arch.zone_names())?` runs at `architecture_from_lint_yaml`, `config/loader.rs::read_policy_from_value`, and `db/lint/catalog/rules.rs::resolve_architecture` (all within W3 scope; `crates/acdd-core/src/lint.rs` remains untouched due to `TASK_SCOPE_CONFLICT`, with no dead wrapper shims). Empty `known_zones` formats as `"(none)"`. Persisted declared round-trip and undeclared rejection are tested.
      6. G6 — Zero N+1 digest SQL & explicit `--rule` short-circuit (#1400 W3-6):
         - `LintIndexData::load_base` preloads `files.digest` on `IndexedFile`; `VerifiedSourceCache::read_with_digest` (`crates/acdd-index/src/db/source.rs`, admitted via `extend-scope`) eliminates per-file `SELECT digest FROM files` while preserving confinement and SHA-256 verification (`InMemory` eval untouched); `collect_heuristic_violations` skips rules excluded by non-empty `request.rule_ids` before file reads/parsing/SQL. Structural/behavioral tests cover all three.
      7. G7 — AC-03 baseline receipt, docs, budget, scope & hygiene (#1401 F4):
         - Post-fix measured per-rule x zone baseline (workspace total and `shared_indexer` zone) across all four heuristic rules + compiled Cargo feature set + confirmation that `.acdd/lint/allow.yaml` is unchanged are recorded in the build receipt / blackboard `notes`.
         - Docs (`indexing.md`, `languages.md`, `mcp-tools.md`, `website/` as applicable) match live behavior.
         - Engine net prod LOC <= 600 (#1403); admitted scope (+ `crates/acdd-index/src/db/source.rs` via `extend-scope`) only; `crates/acdd-core/src/lint.rs`, `Cargo.toml`, `crates/*/Cargo.toml`, `.acdd/workflows/**`, and `.acdd/lint/allow.yaml` untouched.
         - Zero `>=5`-line symbol clones, `dead_tails`, `phantom_tested`, `dangling_calls`, lint errors, or `/tmp/contextunity-test-*` leaks; scoped Clippy (`-D warnings`), scoped tests, `acdd lint eval --rule arch.language_hardcode`, `docs check`, `validate`, `./website/build.sh --check`, and `commitment_integrity` green.

      Explicitly DEFERRED / OUT OF W3 CONTRACT (see #1404; MUST NOT block round 2):
      - Consolidating `validate_zones` into `ArchitectureConfig::validate()` inside `crates/acdd-core/src/lint.rs` + standalone `validate_lint_file_yaml` settings check -> W4 (`selector-facts-and-edge-kinds`).
      - Python `\N{NAME}` named Unicode escapes -> future dependency/UCD table decision + W8 boundary docs (`Cargo.toml` protected).
      - JS Annex B sloppy-mode legacy octal escapes (`\144`, `\0<digit>`) and arbitrary non-`String.raw` user-defined template tags -> future JS Annex B work + W8 boundary docs.
      - Settings-aware / no-DB eval fixtures, `#1396` W2 doc qualification, optional `docs.unused_arch_zone` in-memory test, and optional `modularity.md` cross-reference -> W8 / pre-handoff doc scan.
      - Baseline lexical collisions (`"path"`, `"target"`) and optional `languages/support/**` zone addition -> `LS-006`.
      - Rust `\u{1_F600}` (pinned `tree-sitter-rust 0.21.2`) and `NavigationDetails::serialize` / `typed_facts/binary.rs` splits -> future work.
    - |-
      W4 supervisor decision for dead_tails.unused_public_api on LintCategory::DEFAULT_VERIFY:

      Diagnosis: Cross-crate associated-const resolution is NOT broken (pre-W4 LintCategory::DEFAULT_VERIFY has both cross-crate `references` edges from src/cli/lint.rs:159 and crates/acdd-index/src/db/lint/mod.rs:303, and `acdd lint closed_enums.rs --categories dead_tails` reports 0 errors; `inspect` showed Callers: 0 only because it counts `calls` edges, not `references`). Moving `closed_lint_enum!` out of closed_enums.rs into contracts/facts.rs broke Rust same-file `macro_rules!` projection (crates/acdd-index/src/languages/rust/macros.rs::collect_templates), which dropped `enum LintCategory` / `enum LintSeverity` from closed_enums.rs and severed all cross-crate `references` edges to LintCategory::DEFAULT_VERIFY. That indexer limitation has been routed as a `findings` item for AR-008.

      Decision (reject options 1, 2, 3 — no resolver edit in W4, no spec-owner widening, no allow-list entry, no shims):
      1. Revert `crates/acdd-core/src/lint/closed_enums.rs` to its pre-W4 state so `macro_rules! closed_lint_enum!` stays local to `closed_enums.rs`.
      2. In `crates/acdd-core/src/lint.rs`, restore `#[macro_use] mod closed_enums;` and `closed_lint_enum!` for `ArchRuleKind`, removing `closed_wire_enum` from `use crate::contracts::facts::...`.
      3. In `crates/acdd-core/src/contracts/facts.rs`, remove `pub(crate) use closed_wire_enum;` so `closed_wire_enum!` stays private to `facts.rs` (all 6 fact enums live in `facts.rs` and project cleanly; `duplicates` only scans `Function | Method` nodes so keeping `closed_lint_enum!` locally introduces 0 clones, and `closed_wire_enum!` also differs by generating `parse`).
      4. Rebuild the worktree index (`./target/debug/acdd build`), confirm `acdd lint` passes with 0 errors, then re-run `acdd verify` and submit `build`.
    - |-
      W5 (details-key-selector) pre-triage architectural contract, budget audit, closed edge-case catalog, and canonical owners (architect neon-pretriage-ln005-w5).

      1. BUDGET AUDIT (NO OVERRIDE NEEDED):
      Honest live-code net prod LOC estimate: +42..+80 (expected ~+60 net prod LOC), well below the blueprint/spec cap (~180..200; no approved_max_net_loc override issued):
      - crates/acdd-core/src/contracts/facts.rs: +122..133 (103 production NodeDetailKey variants + macro-generated &'static str associated constants in one private declaration; keep macro private to facts.rs per #1420)
      - crates/acdd-index/src/models/details.rs: -119 (remove duplicate NodeDetailKey struct/impl; re-export from acdd_core::contracts::facts; keep NodeDetailFlags and typed decoders)
      - crates/acdd-core/src/lint/selector.rs: +8..12 (details_keys: Vec<NodeDetailKey>, has_node_fact_predicates, matches_node_facts)
      - crates/acdd-index/src/models/types.rs: +15..25 (shared persisted-detail-key projection helper reusing NavigationDetails / include_navigation_detail rules; test-local RECEIVER_HINT if needed)
      - crates/acdd-index/src/db/lint/types.rs: +12..18 (IndexedNode.details_keys, NodeLintDetails.details_keys, drop 6-key substring fast-path in NodeLintDetails::parse, collect valid non-null keys in from_value, wire ensure_nodes)
      - crates/acdd-index/src/db/lint/catalog/rules.rs: +1..3 (pass details_keys to selector.matches_node_facts)
      - crates/acdd-index/src/db/lint/edit_pulse/rules.rs: +3..8 (populate details_keys in node_to_indexed via shared persisted-detail-key helper)
      - Embedded eval examples in src/: 0 (W5 is a ZoneSelector extension, not a heuristic rule). Docs: docs/reference/configuration.md (+2..5 lines; synced to website/ via website/sync-docs.py).

      2. CLOSED EDGE-CASE CATALOG & ACCEPTANCE LIST (AC-04, INV-RULE-SELECTORS-COVER-FACTS, D-4 #1318):
      - EC-1 [Single vocabulary owner]: NodeDetailKey lives once in acdd_core::contracts::facts and is re-exported by models/details.rs (and models/mod.rs) -> one closed list of the 103 production keys (enum + &'static str consts), zero mirror list, zero parity test, all existing NodeDetailKey::* call sites compile unchanged, macros stay private to facts.rs (#1420), and acdd lint reports 0 dead_tails and 0 duplicates.
      - EC-2 [No dead test-only keys in closed vocabulary]: The 6 #[cfg(test)]-only legacy keys (visibility, returns, export, static, category, receiver_hint) have no production emitter -> excluded from NodeDetailKey enum so rules naming them fail closed; test-only RECEIVER_HINT stays local to models/types.rs #[cfg(test)] if still needed, and models/mod.rs round-trip tests real production NodeDetailKey entries.
      - EC-3 [Fail-closed validation on all 3 ingress surfaces]: Unknown or wrongly cased key in details_keys across acdd validate, .acdd/lint/*.yaml loading, and Markdown acdd-rule blocks -> fails closed via ZoneSelector deserialization/validation naming the bad key and listing valid NodeDetailKey wire names; no index-side second validator.
      - EC-4 [Empty vs predicate-only selector]: (a) details_keys: [] with no other positive criteria -> fails validation as empty selector; (b) details_keys: [async] alone -> valid, has_node_scope() and has_node_fact_predicates() return true, selects across workspace without triggering unmatched_selectors warnings.
      - EC-5 [Boolean semantics]: (a) Multiple keys in details_keys: [k1, k2] -> OR (matches if node carries at least one listed key, matching decorators/node_kinds/visibility/test_roles/entrypoint_categories); (b) Combined with other ZoneSelector fields -> AND across fields.
      - EC-6 [Persisted details parsing beyond 6 keys]: Persisted SQLite node whose nodes.details contains only keys outside the legacy 6-key guard (e.g. {"async":true}, {"route_path":"/items"}, {"is_abstract":true}) -> NodeLintDetails::parse decodes any non-empty JSON object (skipping only non-object or "{}"), populates details_keys, and selector matches; unknown/legacy keys or null values are ignored without error and never match.
      - EC-7 [Persisted lint, acdd lint eval, and live edit_pulse parity]: Real extractor node with (a) present persisted detail (e.g. async, impl_trait, trait_default) -> matches across all three surfaces; (b) stripped/non-persisted detail (async: false, default_export: false, null, "", [], value_flow, column) -> matches none (live node_to_indexed reuses the canonical persisted-detail projection from models/types.rs); (c) intrinsic entrypoint_base -> matches details_keys: [entrypoint] (not entrypoint_base); (d) key a language never emits -> matches nothing, not an error.
      - EC-8 [Rule-kind coverage & doc_integrity]: details_keys on dependency/ownership/cycle/boundary/must_implement rules, external-symbol from, and doc_integrity.from -> flows through has_node_fact_predicates/has_node_scope/selector_matches_node; a doc_integrity rule with a mismatched details_keys predicate does not claim or reclassify a doc diagnostic.
      - EC-9 [Docs & checks]: docs/reference/configuration.md documents details_keys alongside the other node-fact predicates; acdd docs check, acdd validate, and ./website/build.sh --check pass.

      3. CANONICAL OWNERS TO REUSE (SEAM LEVEL):
      - Fact vocabulary: crates/acdd-core/src/contracts/facts.rs (private macro + NodeDetailKey).
      - Index detail re-export & typed decoding: crates/acdd-index/src/models/details.rs (+ models/mod.rs).
      - Persisted detail-key filtering: crates/acdd-index/src/models/types.rs (NavigationDetails / include_navigation_detail).
      - Selector schema & node-fact matching: crates/acdd-core/src/lint/selector.rs (ZoneSelector).
      - Index selector dispatch & node loading: crates/acdd-index/src/db/lint/types.rs (IndexedNode, NodeLintDetails, ensure_nodes) and crates/acdd-index/src/db/lint/catalog/rules.rs (selector_has_internal_criteria, selector_matches_node), automatically feeding arch.rs, docs_lint.rs, eval.rs, and edit_pulse/rules.rs.
      - Docs: docs/reference/configuration.md (synced to website/ via website/sync-docs.py).
      - Tests: crates/acdd-index/src/db/lint/catalog/tests.rs, tests/core/arch_lint.rs, tests/query_context/live_edit_pulse.rs.

      4. REVIEW GATE BOUNDARY (MANDATORY FOR REVIEWERS):
      Reviewers MUST reject ONLY for EC-1..EC-9 items not met or new wrong facts of the same root causes (validation gaps, persisted/eval/live detail-presence drift, mirrored vocabulary lists, or dead_tails/clone/lint regressions). Route all other adjacent items to W8 (builtin-rule-eval-fixtures) as deferred notes — including live-edit registration-derived entrypoint projection (#1423/#1424), batched symbol-scoped ast_pattern evaluation (W7/#1423), extra persisted doc_integrity/precedence fixtures (#1424), languages/mod.rs::emits_visibility or arch.rs:225 cleanup (#1421, languages/ out of W5 scope), and AR-010 crate extraction (#1318).
    - |-
      W5 (details-key-selector) Supervisor Ruling & Builder Checklist (neon-supervisor-ln005-w5; resolves round-3 escalation #1436/#1434, preserves closed list #1427/#1428). Keep the existing uncommitted candidate in .worktrees/LN-005-rule-engine-and-heuristic-detecti-details-key-selector and apply ONLY these targeted fixes:

      1. ROOT-CAUSE CONTRACT — ONE TYPED PRESENCE PREDICATE (zero stringification):
      - Replace the ad-hoc is_blank_semantic (value.to_string() / "null" literal) + persists_detail split with one typed predicate is_present(key: &str, value: &Value) -> bool matching directly on serde_json::Value variants (zero heap allocation, eliminates arch.language_hardcode on "null"):
        * Excluded non-persisted keys (value_flow, column, semantic_facts, named_definition_uncertainties, named_definition_uncertainty_fault) -> false.
        * Value::Null -> false.
        * Value::String(s) if s.is_empty() -> false.
        * Value::Array(a) if a.is_empty() -> false.
        * Value::Object(m) if m.is_empty() -> false.
        * Value::Bool(false) for stripped false flags (async, default_export) -> false; other stored false flags (e.g. generic_impl: false) remain true.
        * All other values -> true.
      - Preserve NavigationDetails::serialize storage encoding unchanged.
      - Apply is_present(key, value) identically across persisted lint, acdd lint eval, and live edit_pulse:
        * Persisted & eval (NodeLintDetails::parse -> persisted_detail_keys(&Value)): filter entries with is_present(key, value) and normalize entrypoint_base -> entrypoint before NodeDetailKey::parse.
        * Live (Node::persisted_detail_keys(&self)): define stored-vs-native precedence to match NavigationDetails::serialize exactly — if self.details contains a raw entry for a key (even null, "", [], or {}), that raw entry takes strict precedence and native_semantic MUST NOT fall back or re-add that key. Only when !has_raw_detail(key) AND native_semantic admits the key (semantic.has(key) for bindings/rebindings/param_types; semantic.string_tests.is_some() for string_tests) AND the native value is non-empty does the live projection include that key.

      2. REQUIRED PARITY MATRIX ROWS (EC-6 / EC-7):
      - Cover all three typed semantic keys (bindings, rebindings, param_types) x (null, "", [], {}) as absent PLUS a non-empty control as present across:
        * Persisted parser unit matrix (including raw-empty-vs-populated-native precedence test on Node::persisted_detail_keys).
        * acdd lint eval matrix (real Rust extractor wildcard caller with empty bindings/rebindings + populated param_types, non-empty shadowing caller control, plus empty-value cases).
        * Tracked persisted + SQLite-live + RAM-live parity matrix in tests/query_context/live_edit_pulse.rs (real Rust extractor wildcard caller with empty bindings/rebindings + populated param_types, non-empty shadowing caller control, and typed empty-value cases).

      3. models/types.rs SIZE DECISION (INV-SPLIT-ALONG-DOMAIN-SEAMS):
      - DECISION: Split along the clean domain seam in this task by relocating the new detail-key presence projection (is_present, persisted_detail_keys, Node::persisted_detail_keys, and any shared pub(super) helper) from crates/acdd-index/src/models/types.rs into sibling crates/acdd-index/src/models/details.rs (already in W5 scope, owns NodeDetailKey/decoding, ~202 LOC).
      - This returns models/types.rs to <= its HEAD baseline (~963 prod LOC, under max_file_prod_lines 1000) and eliminates the candidate-introduced syntax.file_prod_lines_exceeded warning.
      - Do NOT refactor pre-existing models/types.rs items (NavigationDetails::serialize cc=29, NodeSemanticEntry::ingest cc=22, Node.native_semantic field_leak, is_test classifier warnings); those remain deferred to AR-009 via #1433.

      4. DOCS (EC-9):
      - Update docs/reference/configuration.md (and sync website/ via ./website/build.sh --check) so the details_keys description lists empty maps ({}) alongside null, empty strings, and empty lists as absent.

      5. BUDGET:
      - No budget allowance / approved_max_net_loc override needed (current net prod LOC is +73 vs 180 cap; this fix is net ~0 or negative).
    - |-
      W5 (details-key-selector) Supervisor Closed Acceptance Boundary for Round-4 Review (neon-supervisor-ln005-w5; binds impl_review and arch_review).

      CLOSED ACCEPTANCE CRITERIA (reject ONLY if one of these items fails or a regression is introduced against #1427/#1428 EC-1..EC-9):
      1. Single typed predicate: One Value-based is_present(key, value) predicate (no value.to_string(), no "null" string literal, zero new arch.language_hardcode warning) treating non-persisted keys, null, "", [], {}, and false-for-stripped-flags (async, default_export) as absent, and other stored values (including retained false flags) as present.
      2. Stored-vs-native precedence: Applied identically across persisted, eval, and live; live Node::persisted_detail_keys respects NavigationDetails::serialize precedence so a raw blank entry (null/""/[]/{}) in node.details suppresses fallback to native_semantic, and native fallback respects semantic.has(key) + non-emptiness.
      3. Parity matrix: Persisted parser, acdd lint eval, and tracked persisted/SQLite-live/RAM-live parity tests cover bindings, rebindings, and param_types across null, "", [], {}, plus non-empty controls (and raw-blank-over-native precedence).
      4. models/types.rs size & seam: Detail-key projection lives in crates/acdd-index/src/models/details.rs; crates/acdd-index/src/models/types.rs is at or below its HEAD size (< 1000 prod LOC) with zero syntax.file_prod_lines_exceeded warning. Pre-existing models/types.rs items remain deferred to AR-009 via #1433 and MUST NOT be raised as blockers.
      5. Docs & no regression: docs/reference/configuration.md (and synced website/) mentions empty maps alongside null/empty-string/empty-list; EC-1..EC-9 from #1427/#1428, strict Clippy, docs check, validate, and website/build.sh --check pass with zero regressions and within the 180 net prod LOC cap (no budget override issued).

      DO NOT expand scope or raise new findings outside this closed list and #1427/#1428 EC-1..EC-9.
    - |-
      W5 (details-key-selector) Round-5 Supervisor Ruling & Builder Checklist (neon-supervisor-ln005-w5-b; confirms #1441 against #1439/#1440). Keep the existing candidate in .worktrees/LN-005-rule-engine-and-heuristic-detecti-details-key-selector and apply ONLY these two targeted fixes:

      1. SEPARATE STORAGE PREDICATE FROM SELECTOR PRESENCE (#1441 item 1, #1439 item 1):
      - Restore `include_navigation_detail` (unchanged from HEAD) for `NavigationDetails::serialize_details_entries` (`crates/acdd-index/src/models/types.rs:628`) and `NavigationDetails::serialize` (`types.rs:697`) so otherwise-admissible empty maps (e.g. `template_binding: {}`) remain encoded in `nodes.details`.
      - Keep the single typed `is_present(key, value)` predicate in `crates/acdd-index/src/models/details.rs` strictly for selector projection (`persisted_detail_keys` / `live_detail_keys`), where empty maps are treated as absent.
      - Keep `models/types.rs` under 1000 prod LOC (zero `syntax.file_prod_lines_exceeded` warning).
      - Add a focused test proving `NavigationDetails` serialization preserves an otherwise-admissible empty map (e.g. `template_binding: {}`) while persisted and live selector projection treat it as absent.

      2. ADD EXACTLY THE MISSING MATRIX ROWS (#1441 item 2, #1439 item 2 / #1440 item 3):
      - Keep existing real-extractor rows in `tests/core/arch_lint.rs` (`rust_semantic`, `rust_wild`, `rust_plain` already cover empty `bindings`/`rebindings` and empty `param_types` through `eval_rules`) and keep the existing unit raw-over-native matrix in `crates/acdd-index/src/db/lint/catalog/tests.rs`.
      - In `tests/query_context/live_edit_pulse.rs`, add a `plain` caller (`fn plain() { sink(); }`) to `src/typed.rs` so real-extractor persisted, SQLite-live, and RAM-live all cover empty `param_types` alongside `wild` and `shadow`.
      - Because real language extractors (`eval_rules` / RAM-live) cannot emit raw `null`, `""`, or `{}` for `bindings`/`rebindings`/`param_types`, exercise raw `null`, `""`, `[]`, `{}` as absent (plus a non-empty control) for all three keys through the SQLite-backed lint seams:
        * In `tests/core/arch_lint.rs`: via persisted `lint_architecture` against stored `nodes.details` in `ws`.
        * In `tests/query_context/live_edit_pulse.rs`: via persisted lint and SQLite-live `evaluate_edit_pulse` against stored `nodes.details` on an unmodified tracked node.

      Do NOT modify any other behavior, docs, or pre-existing deferred items (#1433). Re-verify and submit.
    - |-
      W5 (details-key-selector) Round-5 Closed Acceptance Note for Reviewers (neon-supervisor-ln005-w5-b; binds impl_review and arch_review).

      CLOSED ACCEPTANCE SCOPE — verify ONLY #1441 remediation and zero regression against #1427/#1428/#1439/#1440:
      1. Storage vs selector separation (#1441 item 1): `NavigationDetails` uses the HEAD storage filter (`include_navigation_detail`, preserving otherwise-admissible empty maps in encoded `nodes.details`), while selector projection (`persisted_detail_keys` / `live_detail_keys` in `models/details.rs`) uses `is_present` (treating empty maps as absent), with a test proving both.
      2. Missing matrix rows (#1441 item 2):
         - Real-extractor surfaces cover `bindings`, `rebindings`, and `param_types` empty + non-empty cases (`rust_semantic`/`rust_wild`/`rust_plain` in `tests/core/arch_lint.rs` `eval_rules`; `shadow`/`wild`/`plain` across persisted, SQLite-live, and RAM-live in `tests/query_context/live_edit_pulse.rs`).
         - SQLite-backed lint seams (`tests/core/arch_lint.rs` persisted lint and `tests/query_context/live_edit_pulse.rs` persisted + SQLite-live on stored `nodes.details`) cover raw `null`, `""`, `[]`, `{}` as absent plus non-empty control for all three typed keys; unit matrix in `catalog/tests.rs` retains raw-over-native precedence. (Do NOT require raw `null`/`""`/`{}` injection through source-only `eval_rules` or RAM-live extractor paths.)
      3. No regression: `models/types.rs` stays < 1000 prod LOC (zero `syntax.file_prod_lines_exceeded`), net prod LOC within 180 cap, EC-1..EC-9 and #1440 criteria 1–5 remain green, and pre-existing `models/types.rs` items remain deferred to AR-009 (#1433).

      DO NOT expand scope or raise new findings outside #1441 and direct regressions.
    - '{"approved_max_net_loc":420,"reason":"Honest live-code net prod LOC audit for W6 (rule-sources-and-emitted-ids) is +235..+405 (expected ~+320..+360; 0 embedded eval examples in src/), exceeding the ~300 spec budget because: (1) pure YAML position owner in acdd-core/src/lint/ covering all 3 rule-entry layouts plus top-level zones: (#1337 item 2) with full YAML structural edge-case handling is +115..+145; (2) closed BuiltinRuleId (34 rules) + BuiltinRuleKind + panic-free typed option handles in acdd-core/src/lint/settings.rs is +120..+160; (3) ArchitectureConfig rule_sources/zone_sources + lint_file.rs + docs.rs + catalog/rules.rs {id,source} disabled list + DuplicateGroup typed rule_id + src/format/lint.rs + db/analyze/file_domains.rs minus deleted RULE_* constants and dead edge kinds in entrypoints.rs/dead_tails.rs is ~+0..+100. Approving 420 prevents artificial budget-squeeze hacks or review-loop reopens."}'
    - |-
      W6 (rule-sources-and-emitted-ids) pre-triage architectural contract, budget audit, closed edge-case catalog, and canonical owners (architect neon-pretriage-ln005-w6).

      1. BUDGET AUDIT & SCOPE EXTENSIONS (APPROVED MAX NET PROD LOC = 420):
      Honest live-code net prod LOC estimate: +235..+405 (expected ~+320..+360; embedded eval examples in src/: 0), exceeding the ~300 spec budget -> machine-readable approval `approved_max_net_loc: 420` posted on `decisions` for `task:rule-sources-and-emitted-ids`.
      Breakdown:
      - crates/acdd-core/src/lint/ (new pure position owner submodule): +115..+145 (single pure YAML position scanner for `rules:` sequence, root sequence, single root mapping, and top-level `zones:` mapping).
      - crates/acdd-core/src/lint/settings.rs: +120..+160 (closed `BuiltinRuleId` for all 34 built-in rules, closed `BuiltinRuleKind` replacing `&'static str`, panic-free typed `RuleSettings::rule` and typed option lookups eliminating string-id/option panics).
      - crates/acdd-core/src/lint.rs (SCOPE EXTENSION REQUIRED): +18..+28 (module/re-export wiring + `RuleSource` owner + `rule_sources`/`zone_sources` on `ArchitectureConfig` with `serde(default, skip_serializing_if)`).
      - crates/acdd-core/src/config/lint_file.rs: +15..+25 (populate `rule_sources` and `zone_sources` from core position owner with `base_line = 1`).
      - crates/acdd-index/src/docs.rs: +8..+16 (call core position owner in `parse_acdd_rule_block` with YAML block base line `fence_line + 1`; emit per-entry lines for `arch_rules` and per-entry `arch_rule_errors`).
      - crates/acdd-index/src/db/lint/types.rs: -10..+2 (re-export canonical `RuleSource` from `acdd-core::lint`).
      - crates/acdd-index/src/db/lint/catalog/rules.rs: +12..+24 (populate `.acdd/lint` `LoadedRule.source` from `arch.rule_sources`, real zone `path`/`line` for `docs.unused_arch_zone` closing #1337 (2), single `disabled_rules: Vec<DisabledRuleEntry>` `{id, source}` replacing `disabled_rules` + `disabled_sources`, typed `BuiltinRuleId` for `docs.*`).
      - crates/acdd-index/src/db/lint/catalog/{engine_catalog.rs, fixtures.rs} + docs_catalog.rs: -4..+6 (`BuiltinRuleKind::Builtin` enum check, typed `BuiltinRuleId`, `{id, source}` disabled list).
      - crates/acdd-index/src/db/lint/duplicates/{types.rs, mod.rs} + edit_pulse/mod.rs: +8..+14 (typed `DuplicateGroup` -> `BuiltinRuleId` mapping, deleting `format!("duplicates.{}", ...)`).
      - crates/acdd-index/src/db/lint/{docs_lint.rs, syntax.rs, design_depth/*, heuristics/*, hygiene/*, eval.rs, mod.rs} + db/analyze/file_domains.rs (SCOPE EXTENSION REQUIRED): -25..-5 (delete all 14 `RULE_*` string constants, route all emitted built-in ids & settings lookups through typed handles, remove dead `routes_to`/`dispatches`/`listens_to` in `hygiene/dead_tails.rs` shrinking it net < 0).
      - crates/acdd-index/src/db/writer/entrypoints.rs: -12..-18 (remove dead `routes_to`/`dispatches`/`listens_to` from `add_delta_candidates`, `cold_ranks`, `project`).
      - src/format/lint.rs (SCOPE EXTENSION REQUIRED): -4..+2 (`render_catalog` reads `{id, source}` from `disabled_rules`, dropping `disabled_sources`).
      - Docs/website: `docs/reference/configuration.md`, `docs/reference/mcp-tools.md`, `website/` (synced via `website/sync-docs.py`).
      Mandatory upfront scope extensions for builder (`acdd extend-scope` before editing):
        1. `crates/acdd-core/src/lint.rs` (parent module of `crates/acdd-core/src/lint/` + `ArchitectureConfig`).
        2. `src/format/lint.rs` (spec requires CLI, MCP, and human catalog output to change together for `{id, source}`).
        3. `crates/acdd-index/src/db/analyze/file_domains.rs` (sole out-of-scope caller of `arch.settings.rule(RULE_COGNITIVE_COMPLEXITY).limit("max_cognitive_complexity")`).

      2. CLOSED EDGE-CASE CATALOG & ACCEPTANCE LIST (CONDITION -> EXPECTED OBSERVABLE OUTCOME):

      [Pillar A: Single Position Owner & Declaring File:Line Provenance — #1307 F2, #1311 G4, #1318, #1325, #1337 (2)]
      - EC-1 [Single pure position owner]: One pure function in `crates/acdd-core/src/lint/` accepts `(yaml: &str, base_line: usize)` -> both `crates/acdd-core/src/config/lint_file.rs` (`base_line = 1`) and `crates/acdd-index/src/docs.rs` (`base_line = fence_line + 1`) call it; `docs.rs` retains only Markdown fence discovery; zero second line finder, zero new YAML dependency (`Cargo.toml` untouched), UTF-8 safe (`is_char_boundary` / line iteration, no raw byte slicing mid-char).
      - EC-2 [All 3 rule layouts + YAML structural edge cases]:
        (a) Mapping with top-level `rules:` sequence (`.acdd/lint/*.yaml`, both compact `rules:\n- id:` and indented `rules:\n  - id:`, plus `-` on its own line followed by indented `id:`) -> returns the exact 1-based line of each rule sequence item (`-`).
        (b) Root sequence (`acdd-rule` block with `- id: R1\n...\n- id: R2\n...`) -> returns the exact 1-based document line of each `-` item.
        (c) Single root mapping (`acdd-rule` block with `id: R1\nkind: ...`) -> returns the block start line (`base_line`, i.e., first YAML line after opening fence).
        (d) Structural hazards: leading `---`, comments (`# ...`), blank lines, CRLF (`\r\n`), nested `- ...` sequences inside a rule (`paths:`, `edge_kinds:`, `examples:`), and multiline block scalars (`|`, `>`, `|-`, `>+`, `|2`) whose body contains lines starting with `- id:` or `rules:` -> none are miscounted as rule entries or shift subsequent rule lines; flow sequence (`rules: [{...}]` / root `[{...}]`) degrades deterministically without panic or index mismatch.
      - EC-3 [Config rule provenance across all consumers]: For any rule declared in `.acdd/lint/<file>.yaml` at line `L` ->
        (a) Arch/docs lint violations carry `rule_source: { path: ".acdd/lint/<file>.yaml", line: L }` (never `acdd.yaml:1`, never omitted when loaded from lint YAML).
        (b) `docs.duplicate_rule_id` (when an `acdd-rule` block collides with a `.acdd/lint` rule) names `already declared at .acdd/lint/<file>.yaml:L`.
        (c) `UNMATCHED_RULE_SELECTOR` warnings from `collect_unmatched_rule_selector_warnings` carry `path: ".acdd/lint/<file>.yaml"` and `line: L`.
        (d) Catalog `rules[].source` shows `".acdd/lint/<file>.yaml:L"` (not `null` / `unrecorded`).
        (e) Programmatic `ArchitectureConfig` without recorded `rule_sources` still works cleanly (omits `rule_source` / falls back to `RuleSource::LINT_CONFIG` label without panicking).
      - EC-4 [Zone declaring file:line — #1337 (2)]: Top-level `zones:` keys in `.acdd/lint/<file>.yaml` (including quoted zone names, skipping comments, nested globs, and block scalars) record `zone_sources[zone] = { path, line }` via the same core position owner -> `docs.unused_arch_zone` emits `path: ".acdd/lint/<file>.yaml"` and `line: Some(L)` (falling back to `RuleSource::LINT_CONFIG` / `line: None` only when unrecorded), so `attach_lint_presentation_uris` resolves to the real lint file.
      - EC-5 [Multi-rule `acdd-rule` blocks]: A Markdown `acdd-rule` block containing a root sequence of 2+ rules -> each rule's stored `arch_rules[].line`, catalog `source`, lint `rule_source`, and per-entry `arch_rule_errors` (validation error or duplicate id within doc) reports that specific entry's line, not the enclosing section heading or opening fence.

      [Pillar B: Catalog Disabled Rules `{id, source}` Single List — #1324 D4, #1325, #1326]
      - EC-6 [Unified `disabled_rules` shape across CLI, MCP, and human output]: `RuleCatalog` drops `disabled_sources` and serializes `disabled_rules` as `Vec<{ id, source? }>` (sorted by `id`, `source` omitted when `None`, whole field omitted when empty) ->
        (a) Disabled `.acdd/lint` rule (`enabled: false`) -> `{ id, source: ".acdd/lint/<file>.yaml:<line>" }`.
        (b) Disabled `acdd-rule` block rule (`enabled: false`) -> `{ id, source: "<doc_path>:<line>" }`.
        (c) Built-in rule disabled via `settings:` -> `{ id, source: "<settings_file>" }`.
        (d) Built-in rule disabled by default declaration (e.g. `dead_tails.unused_public_api`, `syntax.file_prod_lines_exceeded`) -> `{ id }` (`source` omitted).
        (e) `src/format/lint.rs::render_catalog` renders human output from `{ id, source? }` (matching CLI/MCP JSON); `docs_catalog.rs` reads `.id` cleanly.

      [Pillar C: Typed Built-In Rule IDs, Typed Option Lookups & Closed `RuleDecl.kind` — #1317 (2), #1321 A2, #1324 D4]
      - EC-7 [Zero string-literal / `format!`-built emitted built-in IDs and zero panicking string lookups]:
        (a) All 34 built-in rules have a closed typed handle (`BuiltinRuleId` enum in `acdd-core/src/lint/settings.rs`) mapped 1:1 with `BUILTIN_RULES` (completeness verified by construction/test).
        (b) Every built-in emitter across `db/lint/` (`duplicates.*` incl. `duplicates/mod.rs` and `edit_pulse/mod.rs` with zero `format!("duplicates.{}", ...)`, `docs.*`, `syntax.*`, `arch.design_depth.*`, `arch.language_hardcode`, `dead_tails.*`, `cycles.scc`) emits IDs via the typed handle; all 14 local `RULE_*` string constants in `db/lint/` are deleted.
        (c) `RuleSettings::rule` takes the typed handle (total, never panics); panicking `RuleSettings::rule(&str)` and `ResolvedRule::limit(&str)` are deleted; option lookups use typed option handles or non-panicking `Option` APIs; `db/analyze/file_domains.rs` uses the typed handle.
        (d) `RuleDecl.kind` is a closed enum (`BuiltinRuleKind`) instead of `&'static str`, and `engine_catalog.rs` compares against `BuiltinRuleKind::Builtin` (no string comparison against `ArchRuleKind::Builtin.as_str()`).

      [Pillar D: Dead Edge Kinds Removal]
      - EC-8 [No dead `routes_to`, `dispatches`, `listens_to` in entrypoint and `dead_tails` queries]:
        (a) `crates/acdd-index/src/db/writer/entrypoints.rs` (`add_delta_candidates`, `cold_ranks`, `project`) and `crates/acdd-index/src/db/lint/hygiene/dead_tails.rs` (`load_dead_tails_graph`) contain zero references to `routes_to`, `dispatches`, or `listens_to`; `hygiene/dead_tails.rs` net prod LOC <= 0 (strictly shrinks below its 1,189 baseline).
        (b) Existing `handles`-based registration entrypoints (`Route`, `CliCommandRegistration`, `ToolRegistration`, `EventHandlerRegistration`, `MainRegistration`) and `exports`-based dead-tails reachability remain unchanged and pass existing tests.

      [Pillar E: Docs, Website & Hygiene]
      - EC-9 [Docs, website, and verification]: Update `docs/reference/configuration.md` (real `.acdd/lint` `path:line` provenance for rules, `UNMATCHED_RULE_SELECTOR`, `docs.unused_arch_zone`, unified `disabled_rules: [{id, source}]`, plus 1-sentence note per #1330 E2 that `load_checkout_adapter` for roadmap/deps does not validate the current checkout's lint config), `docs/reference/mcp-tools.md` (catalog `disabled_rules` `{id, source}` shape and `.acdd/lint` `path:line` provenance), sync `website/` via `./website/build.sh --check`, and pass `acdd docs check`, `acdd validate`, `acdd lint`, `duplicates`, `dead_tails`, and scoped tests.

      3. CANONICAL OWNERS TO REUSE (SEAM LEVEL):
      - Pure YAML rule/zone position scanner & `RuleSource`: `crates/acdd-core/src/lint/` (new `positions.rs` + re-exports in `crates/acdd-core/src/lint.rs` and `crates/acdd-index/src/db/lint/types.rs`).
      - Built-in declarations, `BuiltinRuleId`, `BuiltinRuleKind`, typed option lookups: `crates/acdd-core/src/lint/settings.rs`.
      - Lint-file loader & merge: `crates/acdd-core/src/config/lint_file.rs` (`architecture_from_lint_yaml`).
      - Markdown `acdd-rule` fence discovery: `crates/acdd-index/src/docs.rs` (`scan_section_events`, `parse_acdd_rule_block`).
      - Rule loading & catalog: `crates/acdd-index/src/db/lint/catalog/rules.rs` (`push_config_rules`, `load_all_rules`, `RuleCatalog`, `build_rule_catalog_from_loaded`), `catalog/engine_catalog.rs`, `catalog/fixtures.rs`, `docs_catalog.rs`.
      - Human catalog renderer: `src/format/lint.rs` (`render_catalog`).
      - Duplicate match-type -> `BuiltinRuleId` mapping: `crates/acdd-index/src/db/lint/duplicates/types.rs` (`DuplicateGroup`), consumed by `duplicates/mod.rs` and `edit_pulse/mod.rs` (leaving `db/traversal/duplicates.rs` untouched).
      - Entrypoint & dead-tails graph queries: `crates/acdd-index/src/db/writer/entrypoints.rs`, `crates/acdd-index/src/db/lint/hygiene/dead_tails.rs`.
      - Tests: unit tests in `crates/acdd-core/src/lint/` (positions + settings), integration matrices in `tests/core/arch_lint.rs`, `tests/core/ast_contracts.rs`, `tests/mcp/context/guide.rs`, `tests/query_context/live_edit_pulse.rs`.

      4. REVIEW GATE BOUNDARY (MANDATORY FOR REVIEWERS):
      Reviewers MUST reject ONLY for EC-1..EC-9 items not met or new wrong facts of the same root causes (e.g. YAML position miscounts on block/nested/comment/CRLF cases, missed `RULE_*` or `format!`-built or string-literal emitted built-in IDs, remaining panicking `&str` settings lookups, missing `disabled_rules` `{id, source}` parity across JSON/human output, remaining `routes_to`/`dispatches`/`listens_to` in entrypoints/dead_tails, or clone/dead_tails/lint regressions).
      Route ALL other adjacent items to W8 (`builtin-rule-eval-fixtures`) or their owning milestone as deferred notes — DO NOT reject W6 for:
      - `apply_builtin_settings` post-pass removal / single evaluator registry / disabled-rule short-circuiting (#1321 A1, #1324 D5 -> W8).
      - Settings-aware embedded eval fixtures & no-DB `acdd lint eval` (#1317 (3), #1326, #1365 -> W8).
      - Carried-over W2-W5 W8 fixture follow-ups (#1388, #1390, #1396, #1409, #1410 (2), #1415, #1423, #1424, #1429, #1431, #1435 -> W8).
      - `INDEX_SEMANTICS_VERSION` bump (`crates/acdd-index/src/models/types.rs` is outside W6 scope).
      - Pre-existing oversized `hygiene/dead_tails.rs` (1,189 prod LOC; W6 strictly shrinks it, routed to AR-010/LS-007 per #1410).
      - Line-level provenance for `settings:` entries (`EffectiveSetting.source` / `RuleOverride.source` remains file-level `<rel_path>`).
      - Exotic YAML constructs outside bounded structural scanning (anchors/aliases `&a`/`*a`, multi-line quoted keys, YAML tags -> route to W8 as deferred notes if ever encountered).
      - AR-010 crate extraction, `RuleSettings` `DerefMut` removal, `parse_settings` folding, `NON_RULE_KEYS`, `load_ws_adapter` alias (#1318, #1321 A3, #1324 D1-D3, #1330 E1/E3 -> AR-010).
    - |-
      W6 scope decision resolving blocker #1451 (architect neon-architect-ln005-w6-scope).

      Decision: Amended docs/milestones/LN-005-rule-engine-and-heuristic-detection-rules.md in the run worktree to add `crates/acdd-core/src/lint.rs` to W6 (`rule-sources-and-emitted-ids`) declared `scope:` (keeping it in dependency-ordered W7 `ast-pattern-combinators-and-rule-merge` and W8 `builtin-rule-eval-fixtures`), and ran `acdd validate`, `acdd docs check`, and `acdd sync` (run generation 182).

      Why: `INV-RESERVED-TASK-SCOPES` (`ScopeContention::Reserved`) intentionally rejects `extend-scope` and `ScopeMode::Lazy` auto-admission into paths declared by any other non-terminal task so sequential tasks cannot silently encroach on downstream files; declared overlap across dependency-ordered tasks is permitted in the spec and admitted directly at `verify`.

      How to proceed (builder-ln005-w6):
      1. Do NOT run `acdd extend-scope` for `crates/acdd-core/src/lint.rs` — it is now in your declared `scope:` (node Version 11), and your existing `extended_scope` (`src/format/lint.rs`, `crates/acdd-index/src/db/analyze/file_domains.rs`) and active claim (Claim Rev 1, Contract Rev 3) are intact.
      2. No re-claim is needed; proceed directly with W6 implementation in `.worktrees/LN-005-rule-engine-and-heuristic-detecti-rule-sources-and-emitted-ids` per #1449 (EC-1..EC-9, approved_max_net_loc: 420).
    - |-
      W6 (rule-sources-and-emitted-ids) Round-2 Architect Decision & Builder Checklist (neon-architect-ln005-w6-r2, owner-delegated, superseding flow-omission wording in #1449/#1450 and resolving #1454).

      1. OWNER DECISION (NO NEW DEPENDENCY):
      Keep `crates/acdd-core/src/lint/positions.rs` as the single pure structural position owner shared by `crates/acdd-core/src/config/lint_file.rs` (`base_line = 1`) and `crates/acdd-index/src/docs.rs` (`base_line = fence_line + 1`). Verified workspace YAML deps: `serde_yaml 0.9.34` exposes no value/node spans (only `Error::location()`), `tree-sitter-yaml` is an optional feature confined to `acdd-index` (`INV-CORE-LEAF`, `ARCH-TREE-SITTER-CONFINED`), and `Cargo.toml` is protected. Do NOT add any dependency.

      2. BUDGET:
      Existing `#1448` approval (`approved_max_net_loc: 420`) stands — candidate is at +297 net prod LOC (+123 headroom); no new budget allowance needed.

      3. CLOSED POSITION CONTRACT (BUILD CHECKLIST):
      (a) Exact 1-based line reporting:
        - Block `rules:` sequence in `.acdd/lint/*.yaml`: plain (`rules:`), double-quoted (`"rules":`), or single-quoted (`'rules':`), optional horizontal whitespace before `:` and optional trailing `# comment`; compact, indented, or dash-alone `-` -> exact 1-based line of each `-` item.
        - Block root sequence in `acdd-rule`: exact 1-based document line of each `-` item.
        - Block `zones:` mapping in `.acdd/lint/*.yaml`: plain or quoted `zones:` key -> exact 1-based line of each direct child zone key (plain, `"quoted":`, `'single':`, including colons inside quotes such as `"api:edge":` / `'api:edge':` and escaped quotes), finding the mapping `:` outside quotes and binding the decoded key name (first declaration wins).
        - Structural hazards skipped without shifting lines: bare `---`, `---` followed by horizontal whitespace/comment (`--- # YAML document header`), bare/commented `...`, `# comments`, blank lines, CRLF, nested `- ...` sequences/globs, and multiline block scalars (`|`, `>`, `|-`, `>+`, `|2`, including on `- key: |`). UTF-8 safe (`char_indices`/line iteration, zero mid-char slicing).
      (b) Enclosing declaration / block-start fallback (NEVER drop declaring file for loaded YAML; NEVER emit opening `fence_line`):
        - Single root block mapping in `acdd-rule` -> `base_line` (`fence_line + 1`).
        - Flow-style `rules:` sequence in `.acdd/lint/*.yaml` (`rules: [{...}]`, multi-line `rules: [\n...\n]`, or `rules:\n  [{...}]`, plain or quoted `rules` key) -> every parsed rule gets `RuleSource { path: rel_path, line: <rules_key_line> }`.
        - Flow-style `zones:` mapping in `.acdd/lint/*.yaml` (`zones: {a: [...]}` or multi-line / next-line flow, plain or quoted `zones` key) -> every parsed zone gets `RuleSource { path: rel_path, line: <zones_key_line> }`.
        - Root flow `.acdd/lint/*.yaml` (`{rules: [...], zones: {...}}`) or any other parsed `.acdd/lint` entry without an exact line -> `RuleSource { path: rel_path, line: 1 }`.
        - Root flow sequence in `acdd-rule` (`[{...}, {...}]`) -> every parsed entry (and per-entry validation/duplicate error) gets the SAME `base_line` (`fence_line + 1`); fix `docs.rs` fallback from `unwrap_or(start_line)` to `unwrap_or(start_line + 1)`.
        - `None` / `RuleSource::LINT_CONFIG` (`"lint configuration"`) is ONLY for programmatic `ArchitectureConfig` without recorded `rule_sources`/`zone_sources`.
        - Exotic YAML (anchors/aliases `&a`/`*a`, merge keys `<<:`, multi-line quoted keys, tags) degrades deterministically to the enclosing `rules:`/`zones:` line or `base_line` without panic or dropping `path`.
      (c) Docs & website reconciliation (`#1454` item 4):
        - Reconcile `docs/reference/configuration.md` line 142 (flow-style rules/zones report the declaring file and enclosing `rules:`/`zones:` line; only programmatic configs omit source) AND line 153 (remove the stale pre-W6 sentence claiming `UNMATCHED_RULE_SELECTOR` carries `path`/`line` only for `acdd-rule` blocks and `.acdd/lint` rules omit `rule_source` / `docs.unused_arch_zone` uses `lint configuration`).
        - Run `./website/build.sh --check` (syncing `website/`), `acdd docs check`, and `acdd validate`.

      4. REQUIRED REGRESSION ROWS (EXTEND EXISTING TEST MATRICES ONLY):
      - `crates/acdd-core/src/lint/positions.rs` unit tests:
        1. Quoted `"rules":` and `'rules':` (block -> exact item lines; flow -> enclosing key line).
        2. `--- # YAML document header` (and `... # end`) before root sequence and before `rules:` -> exact item lines.
        3. Root flow sequence `[{id: a}, {id: b}]` -> consistent `base_line` fallback for every entry.
        4. Quoted zone keys containing colons (`"api:edge":`, `'api:edge':`) and escaped quotes -> exact zone line bound to decoded name.
        5. Flow-style `zones: { flow_zone: [a] }` (and quoted `"zones": { ... }`) -> enclosing `zones:` line fallback.
      - `tests/core/ast_contracts.rs` (`rule_and_zone_sources_record_declaring_lines_for_every_layout`):
        6. Update flow-style row (replacing `flow.rule_sources.is_empty()`) to assert `RuleSource { path, line: <rules_key_line> }` for rules and `RuleSource { path, line: <zones_key_line> }` for zones; add quoted `"rules":` and quoted `"api:edge":` zone rows.
      - `tests/core/arch_lint.rs` (extend existing provenance & Markdown matrices):
        7. Flow-style `.acdd/lint/flow.yaml` with active rule, unmatched-selector rule, disabled rule, and Markdown duplicate-id collision -> verify `.acdd/lint/flow.yaml:<rules_line>` across lint finding `rule_source`, active catalog `source`, `disabled_rules` `{id, source}`, `UNMATCHED_RULE_SELECTOR` `path`/`line`, and `docs.duplicate_rule_id`.
        8. Unused quoted zone `"api:edge"` and flow-style zone `flow_zone` -> `docs.unused_arch_zone` emits real file path and exact / enclosing `zones:` line.
        9. Markdown `acdd-rule` block with `--- # YAML document header` before root sequence (exact lines) and root flow sequence `[{...}, {...}]` (every entry at `fence_line + 1`, never `fence_line`).
    - |-
      W6 (rule-sources-and-emitted-ids) Round-2 Closed Acceptance Note for Reviewers (neon-architect-ln005-w6-r2, owner-delegated; binds impl_review and arch_review).

      CLOSED ACCEPTANCE SCOPE — verify ONLY #1454 remediation against this closed contract and zero regression against #1449/#1450 (EC-1..EC-9) and #1448 (cap 420, unchanged):

      1. Owner & Dependencies:
         - Single pure structural position owner remains `crates/acdd-core/src/lint/positions.rs` (no new YAML dependency; `Cargo.toml` untouched; `serde_yaml 0.9` has no node spans and `tree-sitter-yaml` is confined to `acdd-index`).
      2. Exact Closed Position Contract:
         - Exact 1-based lines required for: block `rules:` sequences (plain, `"rules":`, `'rules':`, compact/indented/dash-alone), block root sequences in `acdd-rule`, and block `zones:` mappings (plain or quoted `zones:` key; plain or quoted zone names including embedded colons `"api:edge":` / `'api:edge':` and escaped quotes), resilient to bare/commented `---` (`--- # ...`) and `...`, comments, blanks, CRLF, nested sequences/globs, and block scalars (`|`, `>`, `|-`, `>+`, `|2`).
         - Enclosing-line fallback required (never dropping declaring `path` for loaded YAML, never emitting `fence_line`):
           * Flow-style `rules: [...]` (single/multi-line, plain/quoted key) -> all parsed rules report `{ path: rel_path, line: <rules_key_line> }` across lint `rule_source`, catalog `rules[].source`, `disabled_rules[].source`, `UNMATCHED_RULE_SELECTOR`, and `docs.duplicate_rule_id`.
           * Flow-style `zones: {...}` (single/multi-line, plain/quoted key) -> all parsed zones report `{ path: rel_path, line: <zones_key_line> }` in `docs.unused_arch_zone`.
           * Root flow `.acdd/lint` file or unresolved `.acdd/lint` entry -> `{ path: rel_path, line: 1 }`.
           * Single root block mapping and root flow sequence in `acdd-rule` -> every entry (and per-entry error) reports `base_line` (`fence_line + 1`).
           * `None` / `RuleSource::LINT_CONFIG` (`"lint configuration"`) ONLY for programmatic `ArchitectureConfig` without recorded sources.
         - Exotic YAML (anchors/aliases `&a`/`*a`, merge keys `<<:`, multi-line quoted keys, YAML tags) is explicitly out of scope for exact per-item lines — deterministic degradation to enclosing line / `base_line` passes; DO NOT reject for exotic YAML.
      3. Docs & Website (`#1454` item 4):
         - `docs/reference/configuration.md` lines 142 and 153 agree with the closed contract above; `./website/build.sh --check`, `acdd docs check`, and `acdd validate` pass.
      4. Required Regression Rows (extended in existing suites):
         - Unit tests in `positions.rs`: quoted `"rules":`/`'rules':`, `--- # comment`, root flow sequence, quoted zone with `:` (`"api:edge":`/`'api:edge':`), flow-style `zones:`.
         - `tests/core/ast_contracts.rs`: flow-style rule & zone enclosing-line assertions (replacing old empty-map assertion), quoted `"rules":`, quoted `"api:edge":`.
         - `tests/core/arch_lint.rs`: flow-style `.acdd/lint` active/disabled/unmatched/duplicate-id provenance, quoted-colon & flow-style `docs.unused_arch_zone`, and Markdown `acdd-rule` `--- # comment` + root flow sequence.

      DO NOT expand scope or raise new findings outside #1454, this closed contract, and direct regressions.
    - '{"approved_max_net_loc":460,"reason":"Audited W6 r2 uncommitted diff: engine-measured +445 (+869/-424 across crates/ and src/) includes 90 lines of inline #[cfg(test)] unit tests counted as prod LOC (84 lines in crates/acdd-core/src/lint/positions.rs lines 202-285 required by #1455, plus 6 net lines in crates/acdd-core/src/lint/settings.rs). True non-test production net LOC is +355 (well within the original #1448 cap of 420), and the r2 production delta (+58 LOC for quoted keys/escapes, comment-suffixed markers, flow enclosing-line fallback, and docs.rs base_line) is tight with zero bloat or duplication. Raising engine cap to 460."}'
    - '{"approved_max_net_loc":460,"reason":"Re-post of #1458 with node_id set (the original lacked node_id so the budget gate could not bind it). Audited W6 r2: engine +445 includes 90 inline #[cfg(test)] lines; production growth is within the #1455 contract."}'
    - '{"approved_max_net_loc":480,"reason":"W6 candidate is at 460/460 (#1459, including 90 inline #[cfg(test)] lines). Raising engine cap to 480 (+20) to cover the #1463 root-shape parameter refactor in positions.rs/docs.rs/lint_file.rs and any inline unit test row without scope creep."}'
    - |-
      W6 Supervisor Build Checklist (reopen for #1463 only; keep existing candidate worktree):
      1. Root-shape API in crates/acdd-core/src/lint/positions.rs: replace the textual top-level 'id:' heuristic in rule_entry_lines with an explicit parsed YAML root shape/layout passed by callers (e.g., RulesSection for .acdd/lint/*.yaml, RootSequence for Markdown Value::Sequence, SingleRule for Markdown non-sequence mapping). SingleRule always returns base_line (fence_line + 1), even when 'id' is absent and a nested 'rules:' sequence is present.
      2. Callers: pass the already-parsed serde_yaml::Value root shape from crates/acdd-index/src/docs.rs::parse_acdd_rule_block and RulesSection from crates/acdd-core/src/config/lint_file.rs::declared_sources. Update positions.rs unit tests to cover the explicit shape (including missing-id single mapping with nested rules:).
      3. Regression row: extend the single-mapping schema-error matrix in tests/core/ast_contracts.rs with the missing-id case (fence line 3, 'kind: forbid_cycles\nrules:\n  - unexpected') asserting arch_rule_errors reports line 4 (fence_line + 1).
      4. Budget & verification: engine net LOC <= 480 (approved above). Run scoped Clippy (-D warnings), affected tests, acdd lint on changed files, docs check, and commitment_integrity before acdd verify / submit.
    - |-
      W6 Supervisor Closed Acceptance Contract (Round 4 — #1463 + no regression ONLY):
      - Scope of review is strictly closed to:
        1. #1463 (EC-5): docs.rs passes the parsed YAML root shape to positions.rs (removing the textual 'id:' heuristic); a single Markdown acdd-rule root mapping without 'id' and with nested 'rules:' reports its schema error at fence_line + 1 (line 4 for fence on line 3), while root sequences and .acdd/lint rules sections keep exact ordinal/fallback lines.
        2. Regression coverage: tests/core/ast_contracts.rs includes the missing-id single-mapping schema-error row asserting line 4, and positions.rs unit tests reflect the explicit root-shape API.
        3. No regression across previously verified EC-1..EC-9, arch_review, clones/dead_tails/lint, and engine net LOC <= 480.
      - DO NOT open new findings outside #1463 and direct regressions from this delta. Record any out-of-scope observations under topic=deferred.
    - '{"approved_max_net_loc":540,"reason":"W6 r5 diff audit confirms honest overage (+533 engine-measured vs 480 in #1466): 116 of the 369 lines in crates/acdd-core/src/lint/positions.rs are inline #[cfg(test)] rows (real non-test prod net LOC is +417, below the initial 420 pre-triage cap), zero clones or dead tails, and the +53 delta over #1466 is strictly the ~32-line quote_state multiline quoted scalar fix for #1470 plus ~21 restored/new inline regression test lines that must not be trimmed."}'
    - |-
      PENDING OWNER APPROVAL — W6 (rule-sources-and-emitted-ids) YAML Position Owner Design Decision (superseding #1455 hand-written scanner after 5 non-converging review rounds: #1454, #1461, #1463, #1470, #1474).

      PROBLEM:
      `crates/acdd-core/src/lint/positions.rs` (253 prod LOC + 116 inline test LOC) re-implements YAML lexing with line heuristics. Each fix for one lexical class (quoted keys, flow collections, multiline quoted scalars) breaks another (plain scalars containing quotes/dashes, root flow continuations). A line scanner cannot converge on a context-sensitive YAML grammar without becoming a YAML lexer.

      OPTIONS COMPARED:
      1A. `unsafe-libyaml = "0.2"` event parser in `crates/acdd-core/src/lint/positions.rs` (`serde_yaml` keeps deserializing):
        - Dependency: ALREADY in `Cargo.lock` (`unsafe-libyaml 0.2.11`, transitive dep of `serde_yaml 0.9.34+deprecated`). ZERO new crates in `Cargo.lock`, zero compile-time/binary-size growth, works offline.
        - Crate placement (ADR 0001 `INV-CORE-LEAF`): Stays in `crates/acdd-core/src/lint/positions.rs` (single owner for `lint_file.rs` + `docs.rs`, ready for AR-010). Pure transpiled Rust (`no_std`, no C build script, no transitive deps); not in `INV-CORE-LEAF` or `state_boundaries.rs` forbidden lists.
        - Correctness: 100% lexer/parser parity with `serde_yaml` (same `libyaml` engine). Solves all 5 rounds natively: quoted/escaped keys (`\u003A`, `\u0072`), block & flow collections (exact per-entry/per-zone lines, including multiline & root flow), multiline quoted/block/plain scalars, quotes/dashes inside plain scalars, commented `---`/`...`, tabs, UTF-8, CRLF, aliases (`*r`).
        - LOC: ~115–135 prod LOC (~35-line RAII wrapper + ~80–100-line depth/state event walker), shrinking `positions.rs` by ~120–140 prod LOC.
        - Risk: ~30 lines of confined `unsafe` (mirroring `serde_yaml::libyaml::parser`, RAII `Drop` -> `yaml_parser_delete` + `yaml_event_delete` on every event; `acdd-core` already has confined `unsafe` in `fs.rs`/`platform/`). `unsafe-libyaml` is frozen alongside deprecated `serde_yaml 0.9`, adding zero new deprecation surface; isolated to one module for future YAML migration.

      1B. `saphyr-parser = "0.0.6"` (pure safe Rust YAML 1.2 event parser) in `crates/acdd-core/src/lint/positions.rs`:
        - Dependency: Adds 2 new crates to `Cargo.lock` (`saphyr-parser`, `arraydeque`; `thiserror 2.0.21` already in `Cargo.lock`). Requires crates.io fetch + `Cargo.lock` update.
        - Crate placement: Same (`crates/acdd-core/src/lint/positions.rs`, `INV-CORE-LEAF` compliant).
        - Correctness: 100% safe Rust, handles all lexical cases; slight YAML 1.2 vs `serde_yaml` YAML 1.1 grammar divergence risk on obscure inputs; pre-1.0 `0.0.x` API stability.
        - LOC: ~85–105 prod LOC (no `unsafe` wrapper), shrinking `positions.rs` by ~150–170 prod LOC.
        - Risk: New `0.0.x` external dep + lockfile churn + minor 1.1/1.2 mismatch risk.

      2. Narrow W6 contract to simple block-style layouts only & strip scanner (no `Cargo.toml` change):
        - Dependency / placement: Zero dep change; stays in `positions.rs` (~120–150 prod LOC).
        - Correctness & risk: DOES NOT SOLVE THE ROOT CAUSE. Even in pure block-style files, a line scanner without quote/scalar lexing still mistakes `- id: ...` inside multiline quoted/plain scalars for real rule entries (silently shifting subsequent rule lines) or must bail out to line 1 on any file containing quotes (breaking real `.acdd/lint/*.yaml` files). High risk of silent wrong lines or round 6+.

      3. Other options ruled out:
        - `tree-sitter-yaml` (in `Cargo.lock`): Disqualified by ADR 0001 `INV-CORE-LEAF` (`acdd-core` forbids `tree-sitter`, `lang-yaml` is optional, `lint_file.rs` lives in `acdd-core`).
        - Workspace-wide `serde_yaml` replacement (`saphyr`/`serde-saphyr`): Out of scope for W6 (touches all 5 workspace crates).

      RECOMMENDATION: Option 1A (`unsafe-libyaml` event parser in `crates/acdd-core/src/lint/positions.rs`).
      (If the owner prefers zero `unsafe` over zero new `Cargo.lock` crates, Option 1B `saphyr-parser = "0.0.6"` is the clean drop-in alternative with the same contract.)

      EXACT OWNER APPROVAL NEEDED (Option 1A):
      1. Protected-path authorization for 2 lines (ZERO `Cargo.lock` diff):
         - `Cargo.toml` (`[workspace.dependencies]`): `unsafe-libyaml = "0.2"`
         - `crates/acdd-core/Cargo.toml` (`[dependencies]`): `unsafe-libyaml = { workspace = true }`
      2. Confirm W6 position contract update:
         - Exact 1-based start line (`base_line + event.start_mark.line`) for every rule entry and zone key across ALL valid YAML layouts (block AND flow, multiline flow, root flow, quoted/escaped keys, aliases).
         - Dash-alone block items (`-\n  id: a`) report the rule mapping's start line (`id: a`, per `YAML_MAPPING_START_EVENT.start_mark.line`) rather than the bare `-` line.
         - `RuleLayout::SingleRule` continues to report `base_line` (`fence_line + 1`).
         - Enclosing `rules:`/`zones:` key line or `base_line` fallback applies only when an entry has no direct event in the stream (e.g. YAML merge key `<<: *base`).
         - Update `docs/reference/configuration.md` + `website/` to reflect exact lines for both block and flow layouts.

      ESTIMATED BUDGET:
      - `positions.rs` drops ~120–140 prod LOC; total W6 engine-measured net LOC drops from +533 to ~+400..+420 (well below the existing #1472 cap of 540; zero additional LOC budget needed).
      - Single clean rebuild + review round, zero remaining YAML lexing tail risk.
    - 'OWNER DECISION 2026-12-13: approve option 1A from the architect proposal. Protected-path authorization for exactly two lines: Cargo.toml [workspace.dependencies] unsafe-libyaml = "0.2" and crates/acdd-core/Cargo.toml [dependencies] unsafe-libyaml = { workspace = true } (already in Cargo.lock 0.2.11 via serde_yaml; no Cargo.lock change). Replace the hand-written line scanner in crates/acdd-core/src/lint/positions.rs with positions read from the libyaml event stream (same parser serde_yaml uses); serde_yaml keeps deserialising. Contract: exact start line for every rule entry and zone key in block and flow layouts; SingleRule keeps fence_line + 1; enclosing-key fallback only when an entry has no own event. Confine unsafe to positions.rs with RAII cleanup.'
    - |-
      W6 (rule-sources-and-emitted-ids) Option 1A Builder Checklist (neon-architect-ln005-w6-1a, implementing OWNER DECISION #1476 / proposal #1475; supersedes #1455 and #1467 scanner contracts).

      Spec amended and synced (spec_digest 34884fa5, run generation 213): `Cargo.toml` and `crates/acdd-core/Cargo.toml` are now admitted in W6's declared `scope:` and milestone `owners:`. `task:rule-sources-and-emitted-ids:build` is `Ready` and claimable (Claim Rev 6, Contract Rev 3; keep existing candidate worktree). Budget remains `540` net prod LOC (#1472; replacing the scanner should bring net LOC well below 540).

      1. PROTECTED-PATH AUTHORIZATION (EXACTLY TWO LINES — ZERO `Cargo.lock` CHANGE):
         - `Cargo.toml` (`[workspace.dependencies]`): add `unsafe-libyaml = "0.2"`
         - `crates/acdd-core/Cargo.toml` (`[dependencies]`): add `unsafe-libyaml = { workspace = true }`
         - `unsafe-libyaml 0.2.11` is already in `Cargo.lock` via `serde_yaml`. Verify `git diff Cargo.lock` is completely empty and `git diff Cargo.toml crates/acdd-core/Cargo.toml` contains ONLY these two lines.

      2. MECHANISM & CONFINED `unsafe` WITH RAII CLEANUP:
         - Replace the hand-written line scanner in `crates/acdd-core/src/lint/positions.rs` with positions read from the `unsafe-libyaml` event stream (same libyaml parser `serde_yaml` uses; `serde_yaml` keeps deserialising).
         - Confine ALL `unsafe` strictly to `crates/acdd-core/src/lint/positions.rs` with RAII `Drop` guards releasing both parser (`yaml_parser_delete`) and event (`yaml_event_delete`) handles on every path (including early returns and parse errors).
         - Keep `crates/acdd-core/src/lint/positions.rs` as the single position owner called by `crates/acdd-core/src/config/lint_file.rs` (`base_line = 1`) and `crates/acdd-index/src/docs.rs` (`base_line = fence_line + 1`, passing parsed root shape so `docs.rs` keeps only Markdown fence discovery).

      3. NEW POSITION CONTRACT (#1476):
         - Exact 1-based start line (`base_line + event.start_mark.line`) for every rule entry and zone key across BOTH block and flow layouts (single-line flow, multi-line flow, next-line flow, root flow, quoted/escaped keys including `\u` escapes and colons in quotes, and aliases).
         - Dash-alone block items (`-\n  id: a`) report the rule mapping's start line (`YAML_MAPPING_START_EVENT.start_mark.line`, i.e., `id: a`) rather than the bare `-` line.
         - `RuleLayout::SingleRule` (single root mapping in `acdd-rule`, with or without `id`, even with nested `rules:`) keeps `base_line` (`fence_line + 1`).
         - Enclosing-key (`rules:`/`zones:`) or `base_line` fallback applies ONLY when an entry has no own event in the stream (e.g. YAML merge key `<<: *base`).
         - `None` / `RuleSource::LINT_CONFIG` (`"lint configuration"`) applies ONLY to programmatic `ArchitectureConfig` without recorded sources.

      4. REQUIRED REGRESSION ROWS (EXTEND EXISTING TEST MATRICES; ALL PRIOR SCANNER REPROS BECOME ROWS):
         - Quoted & escaped keys: plain/`"rules":`/`'rules':`/`"\u0072ules":`, plain/quoted `zones:`, quoted zone keys with colons (`"api:edge":`, `'api:edge':`), escaped quotes, and Unicode escapes (`"api\u003Aedge"`).
         - Flow & next-line flow: inline flow (`rules: [{...}]`, `zones: {a: [...]}`), multiline flow opening on key line, next-line flow (`zones:\n  {\n    flow_zone: ...\n  }` / `rules:\n  [\n    {...}\n  ]`), and root flow (`.acdd/lint` `{rules: [...], zones: {...}}` and `acdd-rule` `[{...}, {...}]`) asserting exact per-entry/per-zone start lines across lint finding `rule_source`, catalog `source`, `disabled_rules`, `UNMATCHED_RULE_SELECTOR`, `docs.duplicate_rule_id`, and `docs.unused_arch_zone`.
         - Quoted & plain multiline scalars containing fake `- id:` markers (both block and flow layouts, asserting valid-entry and per-entry schema-error lines).
         - Quotes & dashes inside plain scalars (`message: Example, "unfinished`, `message: Example - 'unfinished`, plain `- continuation` inside flow) verifying subsequent rules, zones, and schema errors keep exact lines.
         - Commented document markers (`--- # YAML document header`, `... # end`) before root sequence and before `rules:`.
         - Single root mapping in `acdd-rule` with `id` AND without `id` (including with a nested `rules:` sequence) -> both report `base_line` (`fence_line + 1`).
         - Root sequence in `acdd-rule` (compact, indented, dash-alone, and flow) -> exact entry start lines.

      5. DOCS, WEBSITE & VERIFICATION:
         - Reconcile `docs/reference/configuration.md` and sync `website/` (`./website/build.sh --check`) to document exact start lines for both block and flow layouts, `fence_line + 1` for `SingleRule`, and enclosing-key/`base_line` fallback only when an entry has no own event.
         - Run scoped Clippy (`-D warnings`), scoped tests, `acdd query run duplicates` / `dead_tails`, `acdd lint --categories all`, `acdd docs check`, `acdd validate`, `./website/build.sh --check`, and `acdd verify` before submitting.
    - |-
      W6 (rule-sources-and-emitted-ids) Option 1A Closed Acceptance Note for Reviewers (neon-architect-ln005-w6-1a, implementing OWNER DECISION #1476 / proposal #1475; binds impl_review and arch_review; supersedes #1456 and #1468).

      CLOSED ACCEPTANCE SCOPE — verify #1476 compliance against this contract and zero regression against EC-1..EC-9 and budget 540 (#1472):

      1. PROTECTED-PATH & LOCKFILE COMPLIANCE:
         - `Cargo.toml` and `crates/acdd-core/Cargo.toml` are explicitly authorized (#1476) and admitted in W6's synced spec `scope:` for EXACTLY TWO LINES: `unsafe-libyaml = "0.2"` in `Cargo.toml` `[workspace.dependencies]` and `unsafe-libyaml = { workspace = true }` in `crates/acdd-core/Cargo.toml` `[dependencies]`.
         - `Cargo.lock` MUST have zero diff (`unsafe-libyaml 0.2.11` is already present via `serde_yaml`). Reject any extra manifest, lockfile, or workflow diff.

      2. OWNER, LAYER BOUNDARY & CONFINED `unsafe` WITH RAII:
         - Single position owner remains `crates/acdd-core/src/lint/positions.rs` (`INV-CORE-LEAF`, `INV-SINGLE-OWNER`), reading positions from the `unsafe-libyaml` event stream while `serde_yaml` keeps deserialising. Callers remain `crates/acdd-core/src/config/lint_file.rs` and `crates/acdd-index/src/docs.rs` (passing parsed root shape).
         - ALL `unsafe` is confined strictly to `crates/acdd-core/src/lint/positions.rs` with RAII `Drop` cleanup releasing parser (`yaml_parser_delete`) and event (`yaml_event_delete`) handles on normal, early-exit, and error paths.

      3. NEW POSITION CONTRACT (#1476):
         - Exact 1-based start line (`base_line + event.start_mark.line`) for every rule entry and zone key in BOTH block and flow layouts (inline, multiline, next-line, and root flow; quoted and escaped keys; aliases).
         - Dash-alone block items (`-\n  id: a`) report the mapping's start line (`YAML_MAPPING_START_EVENT.start_mark.line`).
         - `SingleRule` (single root mapping in `acdd-rule`, with or without `id`) keeps `base_line` (`fence_line + 1`).
         - Enclosing-key (`rules:`/`zones:`) or `base_line` fallback applies ONLY when an entry has no own event in the stream (e.g., merge key `<<: *base`).
         - `None` / `RuleSource::LINT_CONFIG` applies ONLY to programmatic configs without recorded sources.

      4. REQUIRED REGRESSION ROWS (ALL PRIOR SCANNER REPROS COVERED IN EXISTING MATRICES):
         - Quoted/escaped keys (including colons in quotes and `\u` escapes),
         - Flow & next-line flow (inline, multiline, next-line, and root flow for rules and zones),
         - Quoted & plain multiline scalars containing fake `- id:` (valid entry + schema error),
         - Quotes & dashes inside plain scalars (verifying subsequent rules, zones, and schema errors),
         - Commented `---` / `...` document markers,
         - Single mapping in `acdd-rule` with and without `id` (including nested `rules:`),
         - Root sequence in `acdd-rule` (block and flow).

      5. DOCS, WEBSITE & NON-REGRESSION:
         - `docs/reference/configuration.md` and `website/` match the #1476 contract; `acdd docs check`, `acdd validate`, and `./website/build.sh --check` pass.
         - No regression across EC-1..EC-9, zero clones/dead tails/lint errors, and engine net LOC <= 540 (#1472).
         - DO NOT expand scope outside #1476, this closed contract, and direct regressions; record out-of-scope observations under `topic: deferred`.
    - 'Resolves #1479: the one-line Cargo.lock change (unsafe-libyaml added to acdd-core''s dependency list; no new package or version) is the unavoidable mechanical consequence of owner decision #1476. Cargo.lock is now in LN-005 owners and W6 scope (sync 9379c91b). Fast-forward the task branch, re-verify and submit; no other Cargo.lock change is allowed.'
    - '{"approved_max_net_loc":580,"reason":"W6 candidate is at 534/540 (#1472; 381 non-test prod LOC + 153 inline #[cfg(test)] LOC). Raising engine cap to 580 (+40) strictly to cover scalar anchor/alias key resolution in crates/acdd-core/src/lint/positions.rs (~20-25 prod LOC) and inline unit test headroom for #1482 without scope creep."}'
    - |-
      W6 Supervisor Build Checklist (reopen for #1482 ONLY; keep existing candidate worktree; budget cap raised to 580 above):
      1. Decision: YAML scalar aliases used as mapping keys (`*section` naming `rules:` or `zones:`, and `*key` naming a zone key) are valid YAML accepted by `serde_yaml` and are in-contract under #1476/#1478. Fix in `crates/acdd-core/src/lint/positions.rs` only (no dependency/manifest/lockfile changes, no `docs/` or `website/` churn needed).
      2. Scalar alias resolution in `crates/acdd-core/src/lint/positions.rs`:
         - Read optional null-terminated C-string `anchor` from libyaml events (`YAML_SCALAR_EVENT`, `YAML_ALIAS_EVENT`, and clear/overwrite on `YAML_SEQUENCE_START_EVENT`/`YAML_MAPPING_START_EVENT` if an anchor name is reused on a non-scalar) within the existing confined `unsafe` block.
         - Track `scalar_anchors: BTreeMap<String, String>` in document order while reading the first document in `Node::read`.
         - On `YAML_ALIAS_EVENT`, if the alias anchor resolves in `scalar_anchors`, emit `NodeKind::Scalar(resolved)` while preserving the alias event's own `start_mark.line` (`Node { line, kind }`); otherwise keep `NodeKind::Alias` with its own `line`.
         - `Node::entry("rules")`, `Node::entry("zones")`, and `zone_key_lines` then resolve aliased section keys and aliased zone keys automatically while keeping existing rule-sequence alias marks (`rules: &r [&a {id: a}, *a]`) and `RuleLayout::SingleRule` (`base_line`) unchanged.
      3. Regression rows (extend existing matrices for the three #1482 cases):
         - Aliased top-level `rules:` key (`zones: { &section rules: ["src/**"] }`, `*section: [{ id: ALIAS-RULE, kind: forbid_cycles }]`) -> `ALIAS-RULE` reports its own event line (line 4), not line 1.
         - Aliased top-level `zones:` key (`*section:` referencing `&section zones` with `*key : ["src/**"]` and `direct: ["src/**"]`) -> `alias_zone` and `direct` report their own key/alias event lines (lines 9 and 10), not line 1.
         - Literal `zones:` key with aliased zone name (`*key : ["src/**"]` referencing `&key alias_zone` plus `direct: ["src/**"]`) -> `alias_zone` reports its alias event line (line 6, not anchor line 5) and `direct` reports line 7.
         - Cover these in the existing `positions.rs` unit tests and/or existing loader/lint provenance test matrix (`tests/core/` or `tests/query_context/`), asserting exact lines end-to-end.
      4. Budget & verification: engine net LOC <= 580 (approved above). Keep `Cargo.toml`, `crates/acdd-core/Cargo.toml`, and `Cargo.lock` untouched from the accepted #1476/#1480 state. Run scoped workspace lib+bin Clippy (`-D warnings`), scoped tests, `acdd query run duplicates` / `dead_tails`, `acdd lint --categories all` on changed files, `acdd docs check`, `acdd validate`, and `acdd verify` before submitting.
    - |-
      W6 Supervisor Closed Acceptance Note for Reviewers (binds impl_review and arch_review — #1482 + NO REGRESSION ONLY):
      - Scope of review is strictly closed to:
        1. #1482 fix in `crates/acdd-core/src/lint/positions.rs`: scalar YAML anchors are tracked in document order and scalar aliases resolve to their anchored scalar string while preserving each alias event's own `start_mark.line`. All `unsafe` remains confined to `positions.rs` with RAII `Drop` guards and safe C-string bounds/null checks.
        2. Verified behavior for all three #1482 cases:
           - Aliased top-level `rules:` key -> rule reports its own event line (not line 1).
           - Aliased top-level `zones:` key -> zones report their own key/alias event lines (not line 1).
           - Aliased zone name under literal `zones:` -> aliased zone reports its alias event line (not the `zones:` or anchor line), and direct sibling keys report their own lines.
           - Existing rule-sequence alias marks and `RuleLayout::SingleRule` (`base_line`) remain unchanged.
        3. Regression coverage: existing loader/lint provenance (and/or `positions.rs`) matrix includes the three #1482 cases asserting exact lines.
        4. No regression across previously verified #1478 items / EC-1..EC-9, protected paths (only the #1476/#1480 lines), clones/dead_tails/lint, and engine net LOC <= 580 (approved above).
      - DO NOT open new findings outside #1482 and direct regressions from this delta. Record any out-of-scope observations under `topic: deferred`.
    - '{"approved_max_net_loc":480,"reason":"Pre-triage live-code estimate for W7 (ast-pattern-combinators-and-rule-merge): spec ~300 net prod LOC is undersized once inline #[cfg(test)] lines in prod files and clean CC<=20 decomposition are counted. Breakdown across crates/: crates/acdd-core/src/lint/ast_pattern.rs (+160..200 incl. inline unit tests) + crates/acdd-core/src/lint.rs (+10..15) + crates/acdd-index/src/ast/search.rs (0 net, <=1338 prod LOC ceiling) + extracting AST-pattern engine out of db/lint/arch.rs (~-215, bringing arch.rs below 1000 LOC) into db/lint/ast_pattern.rs (+420..460 total, +205..245 net for combinator evaluation, strict fail-closed leaf checks, symbol-scoped from matching via LintIndexData::ensure_nodes + selector_matches_node, and inline span-algebra tests) + db/lint/edit_pulse/rules.rs (-5..+10) = +375..+470 engine-measured net prod LOC. Approving 480 to prevent budget-loop churn without permitting scope creep."}'
    - |-
      W7 (ast-pattern-combinators-and-rule-merge) Architect Pre-Triage Contract for Builder (seam-level only; binds build).

      0. SCOPE & BUDGET VERIFICATION:
      - Every required edit path is ALREADY in W7 declared scope (`crates/acdd-core/src/lint.rs`, `crates/acdd-core/src/lint/`, `crates/acdd-index/src/ast/search.rs`, `crates/acdd-index/src/db/lint/`, `.acdd/lint/`, `docs/`, `tests/`, `skills/acdd/`, `website/`). Do NOT call `extend-scope` and do NOT touch `config/`, `docs.rs`, `src/format/`, or `Cargo.toml`. Zero TASK_SCOPE_CONFLICT with W8 (`builtin-rule-eval-fixtures`).
      - Approved engine-measured net prod LOC cap: 480 (counts inline `#[cfg(test)]` in `crates/`). Keep `crates/acdd-index/src/ast/search.rs` at <= 0 net prod LOC (<= 1338 prod lines, #1306). Extract AST-pattern compilation/evaluation out of `crates/acdd-index/src/db/lint/arch.rs` (currently 1194 prod LOC, `run_ast_pattern_rules_on_files` cc=60) into a new cohesive `crates/acdd-index/src/db/lint/ast_pattern.rs` so `arch.rs` shrinks below 1000 prod LOC (`INV-SPLIT-ALONG-DOMAIN-SEAMS`) and every new callable stays <= CC 20.

      1. CANONICAL OWNERS TO REUSE (DO NOT DUPLICATE):
      - Schema & validation: `crates/acdd-core/src/lint.rs` (`ArchRuleSpec`, `ArchRuleSpec::validate`, `schema_invalid`) + new `crates/acdd-core/src/lint/ast_pattern.rs` (single owner for `AstPatternSpec` serde/JsonSchema/validation/leaf traversal).
      - Selector & node-fact predicates: `crates/acdd-core/src/lint/selector.rs` (`ZoneSelector::has_node_scope`, `matches_node_facts`) and `crates/acdd-index/src/db/lint/catalog/rules.rs` (`selector_matches_file`, `selector_matches_node`, `rule_catalog` JSON serialization at line 757).
      - Single-parse AST matching: `crates/acdd-index/src/ast/search.rs` (`PreparedAstMatcher`, `search_matchers_in_source`, `SearchPage`, `SEARCH_MATCH_HORIZON`). Expose exact tree-sitter `Range<usize>` byte spans per match on `SearchPage` without altering `ast_grep_search` JSON output.
      - Persisted & eval node data: `crates/acdd-index/src/db/lint/types.rs` (`LintIndexData::ensure_nodes`, `any_file_node`, `is_file_test`, `is_test_location`, `IndexedNode`).
      - Live edit pulse consumer: `crates/acdd-index/src/db/lint/edit_pulse/rules.rs` (`evaluate_ast_pattern_rules`, `node_to_indexed`) must share the exact same AST-pattern evaluator and node-span containment helper as persisted lint / `acdd lint eval`.
      - Eval & catalog seams: `crates/acdd-index/src/db/lint/eval.rs` dispatches through `arch::evaluate_arch_rules` -> `ast_pattern::eval_ast_patterns_batched` automatically; no separate eval path.

      2. CLOSED EDGE-CASE CATALOG & ACCEPTANCE LIST (AC-05 / INV-ONE-RULE-PER-INTENT / #1423):
      Schema & Validation (acdd validate, .acdd/lint loading, acdd-rule block parsing):
      - EC-1 (Backward compat): Plain string `ast_pattern: "foo($X)"` deserializes, validates, and serializes in catalog identically to before.
      - EC-2 (Combinator schema): Structured `ast_pattern` accepts primary producer (`pattern: <str>` OR non-empty `any_of: [<AstPatternSpec>, ...]`) plus optional modifiers (`not`, `inside`, `has`, each a nested `AstPatternSpec`); `deny_unknown_fields` rejects unknown keys.
      - EC-3 (Fail-closed invalid forms): Empty/whitespace leaf string, empty `any_of: []`, combinator object with neither `pattern` nor `any_of` (e.g. `{}` or `{ not: "foo()" }` or `{ inside: "fn $F() { $$$ }" }`), combinator object setting both `pattern` and `any_of`, invalid nested `not`/`inside`/`has`/`any_of` child, or excessive nesting depth (bounded, e.g. <= 16) -> fails validation with an actionable diagnostic naming the rule and field.

      Combinator Evaluation (exact byte spans, single parse per file, Rust + Python + TypeScript):
      - EC-4 (`any_of`): Union of matches across all branches, deduplicated by exact byte span `(start_byte, end_byte)` (overlapping/identical matches emit once) and ordered deterministically by `(start_byte, end_byte)`.
      - EC-5 (`not`): Excludes a candidate match iff its exact byte span matches a `not` match; same-line sibling expressions (e.g. `foo(); bar()` on one line) do NOT falsely exclude each other.
      - EC-6 (`inside`): Keeps a candidate match iff a `inside` match strictly encloses its byte span (`outer.start_byte <= m.start_byte && m.end_byte <= outer.end_byte && outer != m`); same-line nested `foo(bar())` matches `bar()` inside `foo(...)`, while same-line sibling `foo(); bar()` does NOT match.
      - EC-7 (`has`): Keeps a candidate match iff it strictly encloses a `has` match (`m.start_byte <= inner.start_byte && inner.end_byte <= m.end_byte && m != inner`); same-line `if c { bad() }` matches, while same-line `if c {} bad()` does NOT match.
      - EC-8 (Combined & nested modifiers): Multiple modifiers on one combinator (`pattern`/`any_of` + `not` + `inside` + `has`) compose conjunctively (AND), and nested combinators (e.g. `any_of` inside `inside` or `not`) evaluate recursively.
      - EC-9 (Single-parse & strict fail-closed): All leaf patterns of active rules for a language on a file run in one `search_matchers_in_source` pass. In strict mode (`acdd lint`, `acdd lint eval`), ANY leaf hitting `work_limited` (timeout/budget) or `!complete` (match limit) — including a `not`/`inside`/`has` leaf — fails closed with an error naming the rule and file. Explicit `from.languages` with any uncompilable leaf fails closed in strict mode. Non-strict `edit_pulse` degrades without failing the pulse.

      Symbol-Scoped `from` Selection on `ast_pattern` (closes #1423 W7 ownership):
      - EC-10 (Persisted + eval + live-edit parity): When `from.has_node_scope()` is true (`symbols`, `decorators`, `node_kinds`, `visibility`, `test_roles`, `entrypoint_categories`, `details_keys`), `eval_ast_patterns_batched` loads `index.ensure_nodes(conn)` once and admits a match iff an indexed node in `path` whose line span covers the match satisfies `selector_matches_node` (shared containment helper with `edit_pulse`). Matches outside matching nodes emit 0 findings; matches inside matching nodes emit findings on Rust, Python, and TypeScript across persisted `acdd lint`, `acdd lint eval`, and live `edit_pulse`.
      - EC-11 (`include_tests` interaction): `include_tests: false` continues suppressing matches on test lines even when `from` matches; `include_tests: true` admits matches on test lines (including `test_roles` predicates).

      Repository Rule Merge & Equivalence (14 groups, 35 -> 14 rules, removing 21 suffixed siblings):
      - EC-12 (`.acdd/lint/rules.yaml` merges — 8 groups):
        1. `ARCH-INDEX-CONFINED-MANIFEST-READ` (+ `-SHORT`)
        2. `ARCH-SUBPROCESS-CONFINED` (+ `-QUALIFIED`)
        3. `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` (+ `-QUALIFIED`)
        4. `ARCH-SQLITE-NO-UNCONFINED-OPEN` (+ `-QUALIFIED`)
        5. `ARCH-READ-SURFACE-NO-WRITE` (+ `-SHORT`)
        6. `ARCH-READ-SURFACE-NO-FILE-CREATE` (+ `-FS`, `-STD`)
        7. `ARCH-READ-SURFACE-NO-FILE-CREATE-NEW` (+ `-FS`, `-STD`)
        8. `ARCH-READ-SURFACE-NO-ATOMIC-WRITE` (+ `-SHORT`)
      - EC-13 (`docs/` `acdd-rule` merges — 6 groups):
        9. `docs/architecture/indexing.md`: `ARCH-L2-HOTPATH-NO-REGEX-NEW` (+ `-QUALIFIED`)
        10. `docs/architecture/modularity.md`: `INV-GIT-SINGLE-OWNER` (+ `-QUALIFIED`)
        11. `docs/architecture/modularity.md`: `INV-WORKSPACE-SERVICES-SINGLE-OWNER` (+ `-QUALIFIED`)
        12. `docs/architecture/modularity.md`: `INV-WORKSPACE-SERVICES-SINGLE-OWNER-SESSION` (+ `-QUALIFIED`)
        13. `docs/architecture/modularity.md`: `INV-NO-DEAD-CODE-SHIMS` (+ `-INNER`, `-EXPECT`, `-EXPECT-INNER`)
        14. `docs/architecture/modularity.md`: `ARCH-NO-PRIVATE-INTERFACES-ESCAPE` (+ `-INNER`, `-EXPECT`, `-EXPECT-INNER`)
      - EC-14 (Kept separate per #1309 Q2 / AC-05): `ARCH-TEMPDIR-SINGLE-OWNER`, `ARCH-TEMPFILE-SINGLE-OWNER`, `ARCH-NO-HARDCODED-LANG-{RUST,PYTHON,TS,JS}-IN-GENERIC`, `ARCH-NO-HARDCODED-COLLECTION-*`, `ARCH-READ-SURFACE-NO-OPEN-*` remain separate.
      - EC-15 (Examples, live equivalence & docs/test sync): Every merged rule has `examples:` (`fail` covering every former variant, `pass`, and `skip` where exclusions apply) proven by `acdd lint eval`; live `acdd lint --categories arch` reports exact equivalent findings on this repository; update `tests/core/arch_lint.rs:548` (`ARCH-READ-SURFACE-NO-FILE-CREATE-STD` -> `ARCH-READ-SURFACE-NO-FILE-CREATE`), prose refs in `docs/architecture/{indexing,modularity}.md` and `docs/memories/tests-and-hygiene.md`, `docs/reference/{configuration,mcp-tools}.md`, `skills/acdd/`, and `website/` (`./website/build.sh --check`, `acdd docs check`, `acdd validate`).

      3. OUT-OF-SCOPE ITEMS (DO NOT IMPLEMENT IN W7; ROUTED TO W8/AR-010):
      - Live-edit registration-derived entrypoint parity fixtures (#1423 item 1, #1424), settings-aware built-in eval fixtures & no-DB `acdd lint eval` (#1453/#1489), pre-existing `models/details.rs:182` `items_after_test_module` (#1488), `languages/mod.rs::emits_visibility` (#1421 (1)), regex inside AST patterns, and type-aware matching.
    - |-
      W7 (ast-pattern-combinators-and-rule-merge) Architect Closed Acceptance List for Reviewers (binds impl_review and arch_review).

      REVIEW BOUNDARY RULE:
      Reject ONLY for listed acceptance/edge-case items (EC-1..EC-15) not met, architectural/invariant violations (scope, canonical owners, `ast/search.rs` > 1338 prod LOC, `arch.rs` not shrunk below 1000 prod LOC, new callable CC > 20, clones >= 5 lines, dead_tails, lint/Clippy/docs/website check failures, engine net prod LOC > 480), or new wrong facts of the same root causes. Route ALL other adjacent cases (e.g. live-edit registration-derived entrypoint parity #1423/#1424, settings-aware built-in eval fixtures #1453/#1489, pre-existing untouched `models/details.rs:182` `items_after_test_module` #1488, `emits_visibility` #1421, regex/type-aware AST matching) to W8 `builtin-rule-eval-fixtures` as `topic: deferred` notes — DO NOT reject W7 for them.

      APPROVED BUDGET & STRUCTURAL CONSTRAINTS:
      - Approved engine-measured net prod LOC: <= 480 (posted with node_id `task:ast-pattern-combinators-and-rule-merge`).
      - `crates/acdd-index/src/ast/search.rs` must not end larger than 1338 prod lines and must not alter `ast_grep_search` JSON output.
      - `crates/acdd-index/src/db/lint/arch.rs` must shrink below 1000 prod lines by extracting AST-pattern compilation/evaluation into `crates/acdd-index/src/db/lint/ast_pattern.rs`.
      - Canonical owners reused: `acdd-core/src/lint/ast_pattern.rs` (schema/validation), `ZoneSelector::has_node_scope` + `selector_matches_node` (node-scoped matching), `PreparedAstMatcher` / `search_matchers_in_source` (single-parse matching with `Range<usize>` byte spans), `LintIndexData::ensure_nodes` (persisted/eval node facts), shared node-span containment helper between `ast_pattern.rs` and `edit_pulse/rules.rs`.

      CLOSED ACCEPTANCE & EDGE-CASE CHECKLIST (EC-1..EC-15):
      - EC-1: Plain string `ast_pattern` backward compatibility across YAML load, validation, catalog JSON, and evaluation.
      - EC-2: Structured combinator schema (`pattern` OR `any_of`, plus optional `not`, `inside`, `has`; recursive; `deny_unknown_fields`).
      - EC-3: Fail-closed validation on empty leaf, empty `any_of`, missing primary producer (`{}` / `{not:...}` / `{inside:...}`), both `pattern` and `any_of` set, invalid nested child, or excessive nesting depth.
      - EC-4: `any_of` returns deduped union by exact byte span `(start_byte, end_byte)` in deterministic `(start_byte, end_byte)` order.
      - EC-5: `not` excludes by exact byte span match; same-line siblings (`foo(); bar()`) do not falsely exclude each other.
      - EC-6: `inside` keeps matches strictly enclosed by an `inside` match's byte span; same-line nested `foo(bar())` matches, same-line sibling `foo(); bar()` does not.
      - EC-7: `has` keeps matches strictly enclosing a `has` match's byte span; same-line `if c { bad() }` matches, same-line `if c {} bad()` does not.
      - EC-8: Multiple modifiers (`not`/`inside`/`has`) compose conjunctively (AND) and nested combinators evaluate recursively.
      - EC-9: Single parse per file per language; strict mode (`acdd lint`, `acdd lint eval`) fails closed if ANY leaf (including `not`/`inside`/`has`) hits work/timeout limit or match limit, or fails to compile under explicit `from.languages`; `edit_pulse` stays non-strict.
      - EC-10: Symbol-scoped `from` (`symbols`, `decorators`, `node_kinds`, `visibility`, `test_roles`, `entrypoint_categories`, `details_keys`) works identically across persisted `acdd lint`, `acdd lint eval`, and live `edit_pulse` on Rust, Python, and TypeScript via `LintIndexData::ensure_nodes` + `selector_matches_node` (closes #1423 W7 ownership).
      - EC-11: `include_tests: false` suppresses test-line matches even when `from` matches; `include_tests: true` admits them (including `test_roles`).
      - EC-12: All 8 paired groups in `.acdd/lint/rules.yaml` merged (19 -> 8 rules; 11 suffixed siblings removed): `ARCH-INDEX-CONFINED-MANIFEST-READ`, `ARCH-SUBPROCESS-CONFINED`, `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER`, `ARCH-SQLITE-NO-UNCONFINED-OPEN`, `ARCH-READ-SURFACE-NO-WRITE`, `ARCH-READ-SURFACE-NO-FILE-CREATE`, `ARCH-READ-SURFACE-NO-FILE-CREATE-NEW`, `ARCH-READ-SURFACE-NO-ATOMIC-WRITE`.
      - EC-13: All 6 paired groups in `docs/` merged (16 -> 6 rules; 10 suffixed siblings removed): `ARCH-L2-HOTPATH-NO-REGEX-NEW` (`indexing.md`); `INV-GIT-SINGLE-OWNER`, `INV-WORKSPACE-SERVICES-SINGLE-OWNER`, `INV-WORKSPACE-SERVICES-SINGLE-OWNER-SESSION`, `INV-NO-DEAD-CODE-SHIMS`, `ARCH-NO-PRIVATE-INTERFACES-ESCAPE` (`modularity.md`).
      - EC-14: Separate rules preserved per #1309 Q2 / AC-05 (`ARCH-TEMPDIR-SINGLE-OWNER`, `ARCH-TEMPFILE-SINGLE-OWNER`, `ARCH-NO-HARDCODED-LANG-*`, `ARCH-NO-HARDCODED-COLLECTION-*`, `ARCH-READ-SURFACE-NO-OPEN-*`).
      - EC-15: Every merged rule has `examples:` covering all former variants proven by `acdd lint eval`; live `acdd lint --categories arch` reports exact equivalent findings; `tests/core/arch_lint.rs:548`, docs prose (`indexing.md`, `modularity.md`, `tests-and-hygiene.md`, `configuration.md`, `mcp-tools.md`), `skills/acdd/`, and `website/` are updated and pass `acdd validate`, `acdd docs check`, and `./website/build.sh --check`.
    - |-
      W7 Supervisor Build Checklist (reopen for #1499 and #1500 ONLY; keep existing candidate worktree; budget 480 from #1492 stands at +294 with ample headroom — no bump needed):

      1. Root cause (a) — Schema explicit-null rejection & nested diagnostics (crates/acdd-core/src/lint/ast_pattern.rs, EC-3 / #1500):
         - Fix generally across EVERY combinator field (pattern, any_of, not, inside, has), not per-case: distinguish serde field absence from explicit null at the schema boundary and reject explicit null on every field.
         - Ensure every ast_pattern validation and deserialization error (explicit nulls, wrong types like not: 42, unknown nested fields like inside: {bogus: 'bar()'}, empty any_of, etc.) carries both the owning rule id and the nested field path (e.g. ast_pattern.not, ast_pattern.inside.bogus, ast_pattern.any_of) instead of a bare untagged-enum error.

      2. Root cause (b) — Per-(rule, grammar/extension) compilation & complexity split (crates/acdd-index/src/db/lint/ast_pattern.rs, EC-9 / #1500 & #1499):
         - Fix generally, not per-case: compile per (rule, grammar/extension) rather than assuming paths.first() covers every grammar variant in a language bucket (e.g. .ts vs .tsx under TypeScript).
         - Extract one cohesive per-(rule, grammar/extension) compilation helper along that domain boundary so:
           * Non-strict mode (e.g. acdd lint --live-edit) isolates failures to the offending (rule, grammar/extension) pair, skipping only that rule for that grammar/file while keeping valid sibling rules and preserving the single source parse per file.
           * Strict mode (persisted strict lint / acdd lint eval) wraps the grammar/preparation error with both the owning rule id and the failing file path.
           * compile_rules (and every callable in crates/acdd-index/src/db/lint/ast_pattern.rs) has cognitive complexity <= 20 (closing #1499, currently CC 25).

      3. Required regression rows (extend existing matrices; no review-fix test bloat):
         - null any_of: {pattern: 'foo()', any_of: null} -> rejected with rule id + field path.
         - null not: {pattern: 'foo()', not: null} -> rejected with rule id + field path.
         - null inside / null has: {pattern: 'foo()', inside: null} and {pattern: 'foo()', has: null} (and null pattern) -> rejected with rule id + field path.
         - nested-field diagnostic: {pattern: 'foo()', not: 42} and {pattern: 'foo()', inside: {bogus: 'bar()'}} -> rejected with owning rule id + nested field path.
         - .ts/.tsx mixed live pulse: explicit TypeScript scope over src/a.ts + src/b.tsx with a rule whose leaf compiles on .ts and fails on .tsx (e.g. {any_of: ['foo($$$)', '<Foo>bar']}) alongside a valid sibling rule (foo($$$)) -> non-strict live pulse succeeds, isolates only the failing rule on .tsx, and reports the valid sibling rule on .tsx.
         - strict wrapped error: same mixed .ts/.tsx failure in strict mode fails closed naming both the owning rule id and src/b.tsx.
         - complexity: acdd lint crates/acdd-index/src/db/lint/ast_pattern.rs --categories syntax,arch reports 0 violations (compile_rules and all callables CC <= 20).

      4. Verification & guardrails:
         - Keep net prod LOC <= 480 (#1492), arch.rs < 1000 LOC, ast/search.rs <= 1338 LOC, and protected paths untouched.
         - Run scoped workspace lib+bin Clippy (-D warnings), scoped tests (incl. commitment_integrity), acdd query run duplicates / dead_tails (0), acdd lint --categories all on changed files, acdd docs check, acdd validate, /tmp/contextunity-test-* BEFORE == AFTER, and acdd verify before submitting.
    - |-
      W7 Supervisor Closed Acceptance Note for Reviewers (binds impl_review and arch_review — #1499 + #1500 + NO REGRESSION ONLY):
      - Everything else from round 2 (EC-1, EC-2, EC-4..EC-8, EC-10..EC-15, #1496, arch.rs < 1000 LOC, ast/search.rs <= 1338 LOC, eval 157/157, docs/website/validate, budget 480 #1492) already PASSED; do not re-open or expand scope.
      - Acceptance is strictly closed to:
        1. Schema & diagnostics (EC-3 / #1500): explicit null is rejected for every combinator field (pattern, any_of, not, inside, has) via serde absence-vs-null handling, and every ast_pattern validation/deserialization error (including malformed nested children like not: 42 and inside: {bogus: 'bar()'}) names both the owning rule id and nested field path.
        2. Per-(rule, grammar/extension) compilation (EC-9 / #1500): compilation is per (rule, grammar/extension) via a cohesive helper; non-strict mode isolates a failure to that (rule, grammar/extension) pair so a mixed .ts/.tsx live pulse still reports valid sibling rules with a single source parse per file; strict mode wraps the failure with both the owning rule id and failing file path.
        3. Complexity (#1499): compile_rules and every callable in crates/acdd-index/src/db/lint/ast_pattern.rs has cognitive complexity <= 20 (acdd lint crates/acdd-index/src/db/lint/ast_pattern.rs --categories syntax,arch reports 0 violations).
        4. Regression coverage: matrix rows verify null any_of, null not, null inside/has, nested-field diagnostic, .ts/.tsx mixed pulse with valid sibling, strict wrapped error (rule + file), and complexity.
        5. No regression: scoped strict Clippy (-D warnings), scoped tests, duplicates/dead_tails = 0, net prod LOC <= 480 (#1492), arch.rs < 1000 LOC, ast/search.rs <= 1338 LOC, /tmp/contextunity-test-* BEFORE == AFTER.
    - |-
      W7 Supervisor Remediation Checklist (#1506 — EC-3 path-threading gaps inside #1504):

      Root cause: the field/index path is not threaded through every recursion and deserialization step in crates/acdd-core/src/lint/ast_pattern.rs.

      Required contract (keep everything else that already passed untouched — null checks, .ts/.tsx isolation, CC 9 <= 20, +413/480):
      1. Single path-building walk over the parsed value:
         - Replace early serde_json::Value deserialization failure with a single path-building walk over the parsed value that records both sequence index ([i]) and field name (.field) at every level, used by both deserialization failures and semantic validation.
         - Malformed YAML keys (e.g. {pattern: 'foo()', inside: {? [bogus, nested] : 'bar()'}}) and YAML tagged values (e.g. {pattern: 'foo()', inside: !pattern 'bar()'}) inside a combinator must be rejected with BOTH the owning rule id and the enclosing nested field path (e.g. ast_pattern.inside) in both .acdd/lint/*.yaml and fenced acdd-rule doc blocks.
         - Semantic validation must preserve exact indexed paths and name the failing field for empty producers: e.g. {any_of: ['foo()', {pattern: 'bar()', not: {any_of: []}}]} must report ast_pattern.any_of[1].not.any_of (keep the node path only for whole-combinator errors).
      2. Regression matrix updates (no test bloat):
         - Fix the existing nested-empty regression row in crates/acdd-core/src/lint/ast_pattern.rs to assert the full path ast_pattern.any_of[1].not.any_of.
         - Add regression rows for malformed YAML key and YAML tagged value through BOTH .acdd/lint and fenced acdd-rule loaders, asserting the owning rule id and nested field path.
      3. Verification & guardrails:
         - Keep net prod LOC <= 480 (#1492), arch.rs < 1000 LOC, ast/search.rs <= 1338 LOC, all callables CC <= 20 (#1499), and protected paths untouched.
         - Run scoped strict Clippy (-D warnings), scoped tests (incl. commitment_integrity), acdd query run duplicates / dead_tails (0), acdd lint --categories all on changed files, /tmp/contextunity-test-* BEFORE == AFTER, and acdd verify before submitting.
    - |-
      W7 Supervisor Closed Acceptance Note for Reviewers (binds impl_review and arch_review — #1506 + NO REGRESSION ONLY):
      - Everything else from round 3 (explicit null checks for all 5 combinator fields, .ts/.tsx mixed isolation & strict error wrapping, EC-1, EC-2, EC-4..EC-15, compile_rules CC 9 <= 20, +413/480 net prod LOC, arch.rs < 1000 LOC, ast/search.rs <= 1338 LOC, eval 157/157, docs/website/validate) already PASSED; do not re-open or expand scope.
      - Acceptance is strictly closed to #1506 and direct regressions:
        1. One path-building walk over the parsed value records index and field at every level and is used by both deserialization failures and semantic validation.
        2. Malformed YAML key (e.g. non-string mapping key) and YAML tagged value inside a combinator report both the owning rule id and nested field path (e.g. ast_pattern.inside) in both .acdd/lint/*.yaml and fenced acdd-rule doc blocks.
        3. Nested empty any_of inside any_of[1].not reports ast_pattern.any_of[1].not.any_of (while whole-combinator errors keep the node path).
        4. Regression rows assert the full path ast_pattern.any_of[1].not.any_of and cover malformed YAML key and tagged value in both .acdd/lint and fenced acdd-rule sources.
        5. No regression across round-3 passing checks: null checks, .ts/.tsx isolation, CC <= 20, net prod LOC <= 480 (#1492), arch.rs < 1000 LOC, ast/search.rs <= 1338 LOC, scoped strict Clippy (-D warnings), scoped tests, duplicates/dead_tails = 0, /tmp/contextunity-test-* BEFORE == AFTER.
      - Do not open new findings outside #1506 and direct regressions; record any out-of-scope observations under topic: deferred.
    - |-
      W7 Supervisor Convergence Decision & Builder Checklist (reopen after round-4 #1511 — CLOSED EC-3 CONTRACT; keep existing candidate worktree; budget 480 from #1492 stands):

      1. Closed EC-3 Combinator Diagnostic Contract (W7 vs W8 boundary):
         - Every malformed `ast_pattern` combinator that reaches `AstPatternSpec` schema/semantic validation MUST fail closed in BOTH `.acdd/lint/*.yaml` and fenced `acdd-rule` blocks with:
           * the owning rule id (`rule '<id>'`), AND
           * the full field path from `ast_pattern` including sequence indices (`[i]`) and the final failing field name (e.g. `ast_pattern.any_of[1].not.pattern`, `ast_pattern.any_of[1].not.any_of`, `ast_pattern.inside.bogus`, `ast_pattern.not`).
           * Enclosing object path (e.g. `ast_pattern.inside` or `ast_pattern.any_of[1]`) is used ONLY for whole-object errors (non-string/tagged key on that mapping, missing primary producer, doubled primary producer, or nesting depth > 16).
         - Duplicate mapping keys (e.g. `{pattern: 'foo()', inside: {pattern: 'bar()', pattern: 'baz()'}}`):
           * DECIDED: YAML parser-level duplicate-key rejection before `ArchRuleSpec` (and its `id`) is constructed is ACCEPTED as final behavior. It MUST fail closed in BOTH `.acdd/lint/*.yaml` and fenced `acdd-rule` blocks reporting the nested field path (`ast_pattern.inside` / `rules[0].ast_pattern.inside`) and duplicate-key reason (plus loader file/location); it is NOT required to include the rule id (consistent with duplicate keys everywhere else in `ArchRuleSpec`).
         - W7 vs W8 split: W7 owns all 16 rows below (15 rule-attributed schema/semantic rows + 1 YAML parse-time duplicate-key row). Zero EC-3 diagnostic items are deferred to W8 `builtin-rule-eval-fixtures` (W8 keeps only its planned scope plus existing deferred notes #1505 and #1512).

      2. Minimal Code Fixes in `crates/acdd-core/src/lint/ast_pattern.rs` (2 targeted lines; keep everything else untouched):
         - Tagged mapping key (#1511 item 1): in `AstPatternSpec::from_object`, match `let Value::String(name) = key else { return Self::Invalid(path.to_owned(), "keys must be strings".into()); };` instead of `key.as_str()` (which unwraps `Value::Tagged`).
         - Empty nested `pattern` suffix (#1511 item 3): in `AstPatternSpec::validate`, change `(Some(pattern), None) if pattern.trim().is_empty()` to emit `format!("{ctx}.pattern must not be empty")` (matching `.any_of` right below it).

      3. Mandatory Single Table-Driven Matrix Through BOTH Loaders (`tests/core/arch_lint.rs`):
         Expand `malformed_ast_pattern_shapes_report_rule_id_and_field_in_lint_files_and_acdd_rule_blocks` into ONE closed 16-row table run through BOTH `validate_lint_file_yaml` (`.acdd/lint/*.yaml`) AND `docs::extract_with_details_with_zones` (fenced `acdd-rule` block), asserting the exact contract for every row:
         - Row 1 (wrong type, root): `42` -> `rule '<id>'` + `ast_pattern must be a pattern string or an object`
         - Row 2 (wrong type, `pattern`): `{ pattern: 7 }` -> `rule '<id>'` + `ast_pattern.pattern must be a string`
         - Row 3 (wrong type, `any_of`): `{ any_of: 'foo()' }` -> `rule '<id>'` + `ast_pattern.any_of must be a list`
         - Row 4 (wrong type, modifier): `{ pattern: 'foo()', not: 42 }` -> `rule '<id>'` + `ast_pattern.not must be a pattern string or an object`
         - Row 5 (explicit `null`, all 5 fields incl. nested): `{ any_of: ['a'], pattern: null }` (`ast_pattern.pattern must not be null`), `{ pattern: 'a', any_of: null }` (`ast_pattern.any_of must not be null`), `{ pattern: 'a', not: null }` (`ast_pattern.not must not be null`), `{ pattern: 'a', inside: null }` (`ast_pattern.inside must not be null`), `{ any_of: ['a', { pattern: 'b', has: null }] }` (`ast_pattern.any_of[1].has must not be null`) — each with `rule '<id>'`
         - Row 6 (empty root pattern): `'   '` -> `rule '<id>'` + `ast_pattern must not be an empty pattern`
         - Row 7 (empty nested `pattern` field): `{ any_of: ['foo()', { pattern: 'bar()', not: { pattern: '  ' } }] }` -> `rule '<id>'` + `ast_pattern.any_of[1].not.pattern must not be empty`
         - Row 8 (empty nested `any_of` list): `{ any_of: ['foo()', { pattern: 'bar()', not: { any_of: [] } }] }` -> `rule '<id>'` + `ast_pattern.any_of[1].not.any_of must not be empty`
         - Row 9 (missing primary producer, nested): `{ any_of: ['foo()', { has: 'bar()' }] }` -> `rule '<id>'` + `ast_pattern.any_of[1] requires 'pattern' or a non-empty 'any_of'`
         - Row 10 (doubled primary producer): `{ pattern: 'a', any_of: ['b'] }` -> `rule '<id>'` + `ast_pattern sets both 'pattern' and 'any_of'`
         - Row 11 (unknown key, nested): `{ pattern: 'foo()', inside: { bogus: 'bar()' } }` -> `rule '<id>'` + `ast_pattern.inside.bogus is an unknown field`
         - Row 12 (non-string key, nested): `{ pattern: 'foo()', inside: { ? [bogus, nested] : 'bar()' } }` -> `rule '<id>'` + `ast_pattern.inside keys must be strings`
         - Row 13 (tagged key, nested): `{ pattern: 'foo()', inside: { !key pattern: 'bar()' } }` -> `rule '<id>'` + `ast_pattern.inside keys must be strings`
         - Row 14 (tagged value, nested): `{ pattern: 'foo()', inside: !pattern 'bar()' }` -> `rule '<id>'` + `ast_pattern.inside must be a pattern string or an object`
         - Row 15 (excessive depth > 16): 17-level nested `{ pattern: 'x', not: { ... } }` -> `rule '<id>'` + `ast_pattern` + `.not` path + `nests combinators deeper than 16 levels`
         - Row 16 (duplicate mapping key, nested, YAML parser-level): `{ pattern: 'foo()', inside: { pattern: 'bar()', pattern: 'baz()' } }` -> fails closed in BOTH loaders with `ast_pattern.inside` + `duplicate` (rule id NOT required)
         Also update the unit test in `crates/acdd-core/src/lint/ast_pattern.rs` if any row asserts the old `.pattern` phrasing.

      4. Verification & Guardrails:
         - Keep net prod LOC <= 480 (#1492), `arch.rs` < 1000 LOC, `ast/search.rs` <= 1338 LOC, all callables CC <= 20 (#1499), and protected paths untouched.
         - Run scoped strict Clippy (`-D warnings`), scoped tests (incl. `commitment_integrity`), `acdd query run duplicates` / `dead_tails` (0), `acdd lint --categories all` on changed files, `/tmp/contextunity-test-*` BEFORE == AFTER, and `acdd verify` before submitting.
    - |-
      W7 Supervisor Closed Acceptance Note for Reviewers (binds impl_review and arch_review — CONVERGENCE GATE: ONLY THE 16-ROW EC-3 TABLE AND DIRECT REGRESSIONS CAN BLOCK):

      - Everything else from rounds 1–4 (arch_review PASSED in round 4; EC-1, EC-2, EC-4..EC-15, .ts/.tsx isolation & strict error wrapping, compile_rules CC 9 <= 20, eval 157/157, docs/website/validate, budget 480 #1492) ALREADY PASSED. Do NOT re-open or search for new speculative EC-3 variants outside the closed table below.
      - Supervisor Decision on EC-3 Convergence:
        1. Duplicate mapping keys (`{ pattern: 'foo()', inside: { pattern: 'bar()', pattern: 'baz()' } }`) detected by `serde_yaml` before `ArchRuleSpec` (and its `id`) is constructed are ACCEPTED as YAML parse-time errors: reporting nested field path (`ast_pattern.inside` / `rules[0].ast_pattern.inside`) + `duplicate` + loader file/location WITHOUT the rule id is the intended contract (consistent with duplicate keys across the rest of `ArchRuleSpec`). Do NOT reject for missing rule id on duplicate mapping keys.
        2. W7 vs W8 boundary: zero EC-3 items are deferred to W8 `builtin-rule-eval-fixtures`.
        3. ONLY failures on the 16 rows of the closed EC-3 paired-loader matrix (or direct regressions in previously passing gates) can block acceptance:
           - Row 1: wrong type root (`42`) -> `rule '<id>'` + `ast_pattern must be a pattern string or an object`
           - Row 2: wrong type `pattern` (`{ pattern: 7 }`) -> `rule '<id>'` + `ast_pattern.pattern must be a string`
           - Row 3: wrong type `any_of` (`{ any_of: 'foo()' }`) -> `rule '<id>'` + `ast_pattern.any_of must be a list`
           - Row 4: wrong type modifier (`{ pattern: 'foo()', not: 42 }`) -> `rule '<id>'` + `ast_pattern.not must be a pattern string or an object`
           - Row 5: explicit `null` on all 5 fields (`pattern`, `any_of`, `not`, `inside`, nested `any_of[1].has`) -> `rule '<id>'` + `ast_pattern.<full_path> must not be null`
           - Row 6: empty root pattern (`'   '`) -> `rule '<id>'` + `ast_pattern must not be an empty pattern`
           - Row 7: empty nested `pattern` (`{ any_of: ['foo()', { pattern: 'bar()', not: { pattern: '  ' } }] }`) -> `rule '<id>'` + `ast_pattern.any_of[1].not.pattern must not be empty`
           - Row 8: empty nested `any_of` (`{ any_of: ['foo()', { pattern: 'bar()', not: { any_of: [] } }] }`) -> `rule '<id>'` + `ast_pattern.any_of[1].not.any_of must not be empty`
           - Row 9: missing primary producer nested (`{ any_of: ['foo()', { has: 'bar()' }] }`) -> `rule '<id>'` + `ast_pattern.any_of[1] requires 'pattern' or a non-empty 'any_of'`
           - Row 10: doubled primary producer (`{ pattern: 'a', any_of: ['b'] }`) -> `rule '<id>'` + `ast_pattern sets both 'pattern' and 'any_of'`
           - Row 11: unknown key nested (`{ pattern: 'foo()', inside: { bogus: 'bar()' } }`) -> `rule '<id>'` + `ast_pattern.inside.bogus is an unknown field`
           - Row 12: non-string key nested (`{ pattern: 'foo()', inside: { ? [bogus, nested] : 'bar()' } }`) -> `rule '<id>'` + `ast_pattern.inside keys must be strings`
           - Row 13: tagged key nested (`{ pattern: 'foo()', inside: { !key pattern: 'bar()' } }`) -> `rule '<id>'` + `ast_pattern.inside keys must be strings`
           - Row 14: tagged value nested (`{ pattern: 'foo()', inside: !pattern 'bar()' }`) -> `rule '<id>'` + `ast_pattern.inside must be a pattern string or an object`
           - Row 15: excessive depth > 16 -> `rule '<id>'` + `ast_pattern` + nested `.not` path + `nests combinators deeper than 16 levels`
           - Row 16: duplicate mapping key nested (`{ pattern: 'foo()', inside: { pattern: 'bar()', pattern: 'baz()' } }`) -> fails closed in BOTH loaders with `ast_pattern.inside` + `duplicate` (rule id NOT required)
      - Review procedure: check that `from_object` uses `Value::String(name)`, `validate` emits `{ctx}.pattern must not be empty`, all 16 rows pass in the single paired-loader table-driven matrix across both `.acdd/lint/*.yaml` and fenced `acdd-rule` blocks, and no round-4 passing gate regressed (net prod LOC <= 480, `arch.rs` < 1000, `ast/search.rs` <= 1338, CC <= 20, scoped strict Clippy `-D warnings`, scoped tests, duplicates/dead_tails = 0, `/tmp/contextunity-test-*` BEFORE == AFTER). Do not invent new EC-3 edge-case variants; record any out-of-scope observations under `topic: deferred`.
    - 'W7 Builder Checklist (#1517, test-only in tests/core/arch_lint.rs, NO production changes): in the existing paired-loader matrix, row 15 must assert rule ''R-SHAPE'' + full nested ast_pattern(.not x16) path + ''nests combinators deeper than 16 levels'' on both loaders, and row 16 must assert ast_pattern.inside + duplicate-key reason + source/loader location on both loaders (fold the standalone YAML check into row 16; keep the parser-level rule-ID exception), then re-run scoped verify and submit.'
    - 'W7 Supervisor Closed Acceptance Note for Reviewers (round 6, binds impl_review and arch_review): production code is already accepted (#1517 confirmed all 16 EC-3 rows emit required diagnostics on both loaders; arch_review passed in round 5). ONLY the two test-only assertions in tests/core/arch_lint.rs (row 15: rule ''R-SHAPE'' + full nested ast_pattern(.not x16) path + depth reason on both loaders; row 16: ast_pattern.inside + duplicate-key reason + source/loader location on both loaders within the matrix, keeping the rule-ID exception) and direct regressions (no production changes, scoped tests/Clippy/lint/verify clean) can block.'
    - 'Closed acceptance scope for W7 review (@task:ast-pattern-combinators-and-rule-merge:review.impl_review @task:ast-pattern-combinators-and-rule-merge:review.arch_review): production behavior was verified in rounds 5-6 and arch passed; gate acceptance strictly on the two #1522 test-structure items (row 15 fenced-block `rule ''R-SHAPE''` assertion; row 16 location expectations moved into the row-16 matrix entry for both loaders, keeping the parser-level rule-id exception). Anything else is a deferred note.'
    - |-
      W8 (builtin-rule-eval-fixtures) Deferred Backlog Routing Table & Scope Audit (neon-pretriage-ln005-w8).

      SCOPE AUDIT (Step 0):
      - Open tasks in LN-005: W0-W7 Completed, selectors-edge-kinds-and-sources Cancelled; W8 is the ONLY open task (zero TASK_SCOPE_CONFLICT).
      - Admitted two additional LN-005 spec-owned paths to W8 scope in docs/milestones/LN-005-rule-engine-and-heuristic-detection-rules.md (validated via acdd validate, acdd docs check, acdd sync):
        1. crates/acdd-index/src/models/details.rs — REQUIRED to fix pre-existing strict all-targets Clippy clippy::items_after_test_module at line 182 (would otherwise fail root:run_tests).
        2. src/format/lint.rs — ADMITTED so render_eval can format not_applicable eval items if emitted.
      - src/cli/lint.rs needs NO edit (already passes Option<&CodeMapReader> to db_lint::eval_rules).

      DEFERRED BACKLOG TRIAGE (every deferred note routed to W8 / builtin-rule-eval-fixtures across the run):
      | Blackboard ID(s) | Topic / Item | Decision | Reason |
      |---|---|---|---|
      | #1317(3), #1321(A1), #1324(D5), #1358, #1365(2), #1372(2), #1377, #1382, #1399, #1404(4), #1418(4), #1453(1), #1469(1), #1473(2), #1481(2), #1489(2a), #1497(2a) | Single built-in evaluator registry, delete apply_builtin_settings, skip disabled rules, carry default invariants (dead_tails/duplicates/weakened_assertions), settings-aware lazy fixtures at eval seam, no-DB acdd lint eval | W8 (IN SCOPE) | Core AC-07 & W8 spec target. |
      | #1453(3), #1469(2), #1473(1), #1481(1), #1488(2), #1489(1), #1497(2b), #1512 | Pre-existing clippy::items_after_test_module in crates/acdd-index/src/models/details.rs:182 | W8 (IN SCOPE) | Admitted to W8 scope (0 net LOC move of #[cfg(test)] mod tests to EOF); blocks root:run_tests if unfixed. |
      | #1396, #1404(2-3), #1415(2) | docs/reference/languages.md boundary clarifications (W2 chain-mark & direct-conversion; W3 custom template tags vs String.raw; Python \N{NAME} & JS Annex B octal boundaries) | W8 (IN SCOPE) | docs/ is in W8 scope; 0 prod LOC; closes W2/W3 doc debt. Actual Python \N{NAME} / JS Annex B / Rust \u{1_F600} impl remains LS-006 / future grammar upgrade. |
      | #1409(1) | tests/query_context/selector_ergonomics.rs same-line fixture sorts rows before asserting order | W8 (IN SCOPE) | tests/ is in W8 scope; 0 prod LOC; assert raw column order (33, 39). |
      | #1415(1) | tests/core/ast_contracts.rs lang-rust cfg misplaced on settings-only test instead of Rust AST metrics fixture | W8 (IN SCOPE) | tests/ is in W8 scope; 0 prod LOC; 1-line attribute fix. |
      | #1453(2), #1489(2a) | Duplicate-group tie ordering (MatchType declaration order: exact before block) | W8 (IN SCOPE) | Fits naturally into duplicates.* built-in eval fixtures; 0 extra prod LOC. |
      | #1424(1), #1429(3), #1435(1) | Persisted doc_integrity mismatch/default diagnostic & path-only selector assertions | W8 (IN SCOPE, tests only) | Fits in tests/ or docs.* eval coverage; 0 prod LOC. |
      | #1402(3a) | Optional in-memory assertion that docs.unused_arch_zone treats arch.language_hardcode.zones as used | W8 (OPTIONAL, tests only) | Already verified live = 0; 0 prod LOC if added to docs.unused_arch_zone eval/tests. |
      | #1462, #1469(1), #1473(2) | YAML positions.rs Unicode escapes & tab-after-dash | CLOSED IN W6 | #1481 confirmed Unicode escapes pass W6 unsafe-libyaml matrices and -\t is rejected by serde_yaml. |
      | #1423(2), #1429(2), #1435(3) | Symbol-scoped ast_pattern node-fact predicate parity row | CLOSED IN W7 | #1497 confirmed W7 covered Rust/Python/TS symbol-scoped ast_pattern in eval and live-pulse. |
      | #1388, #1390(1-3), #1409(2), #1410(2), #1365(1), #1399, #1402(2), #1421(1) | Grouped conversion callee, StringTestCollector short-circuit, arm_subject compile check, parenthesized/computed String.raw, ast/literals.rs comment extra, hardcode baseline precision, languages/support/** zone, emits_visibility trait | LS-006 | Outside W8 scope (ast/ and languages/ not in W8); LS-006 owns language facts layer & AST extraction. |
      | #1423(1), #1424(2), #1429(1), #1435(1), #1497(1) | Registration-derived entrypoint live-edit parity & intrinsic-vs-registration entrypoint precedence in eval | LN-006 | Requires edit_pulse/selector behavior outside W8 AC-07 built-in evaluator registry; LN-006 owns next lint rules & parity expansions. |
      | #1431, #1435(2), #1488(1), #1489(2b), #1505, #1402(3b), #1321(A3), #1324(D1-D3), #1330(E1,E3), #1421(2) | must_implement unresolved-name target decorators/languages, positions.rs scalar-anchor shadowed by collection-anchor, ast_pattern same-line repeated-call dedup, VerifiedSourceCache sharing, RuleSettings validation fold / DerefMut, enforced_invariant_ids live-config, NON_RULE_KEYS, load_ws_adapter alias, arch.rs NodeKind::Impl | AR-010 | Pre-existing rule-engine/core-lint polish unrelated to AC-07; AR-010 owns lint crate extraction (acdd-lint) & db/lint cleanup. |
      | #1314, #1420 | Host test_case literal adoption; cross-file macro_rules! projection | AR-008 | AR-008 owns canonical file roles, host test-role adoption, and shared classifiers. |
      | #1349, #1433 | models/types.rs oversized callables (NavigationDetails::serialize cc=29, NodeSemanticEntry::ingest cc=22), typed_facts/binary.rs (1,017 LOC) split | AR-009 | AR-009 owns design-depth & oversized-callable remediation. |
      | #1410(1) | hygiene/dead_tails.rs (1,185 LOC) oversized callables decomposition | LS-007 (and AR-010) | LS-007 owns staged cognitive-complexity remediation down to the limit. |
      | #1317(1), #1321(A4), #1379(3), #1404(4) | configuration.md heading slug + README.md:85, skills/acdd/references/tool-catalog.md, modularity.md cross-ref | Pre-handoff docs scan | README.md is outside W8 scope; reconciled in mandatory pre-handoff documentation scan before root:handoff. |
    - '{"approved_max_net_loc":650,"reason":"Live-code estimate for W8 (builtin-rule-eval-fixtures): ~70 core settings/examples schema & validation + ~220 exhaustive 33-rule evaluator registry & single common-settings dispatch (net of deleting apply_builtin_settings and eval/design_depth special cases) + ~200 settings-aware embedded fixtures built only at eval seam, no-DB eval parity, LS-005 intra_crate_type_homonym & shallow_module examples, and format/lint.rs + ~60 inline #[cfg(test)] in prod files = ~550 net prod LOC; 650 provides bounded headroom without review-loop budget churn (models/details.rs clippy fix is 0 net LOC)."}'
    - |-
      W8 (builtin-rule-eval-fixtures) Architect Pre-Triage Contract: Closed Edge-Case Catalog, Acceptance List & Canonical Owners (neon-pretriage-ln005-w8; seam-level only, see routing table #1530 & budget approval #1531).

      0. SCOPE & BUDGET:
      - Synced W8 scope already includes `crates/acdd-core/src/lint.rs`, `crates/acdd-core/src/lint/`, `crates/acdd-core/src/config/`, `crates/acdd-index/src/db/lint/`, `crates/acdd-index/src/models/details.rs`, `src/format/lint.rs`, `.acdd/lint/`, `docs/`, `tests/`, `skills/acdd/`, `website/`. Zero TASK_SCOPE_CONFLICT; do NOT call `extend-scope` and do NOT touch `Cargo.toml`, `src/cli/lint.rs`, `ast/`, or `languages/`.
      - Approved engine-measured net prod LOC cap: 650 (#1531; engine counts inline `#[cfg(test)]` in prod files and embedded eval examples in `src/`). Shrink `crates/acdd-index/src/db/lint/catalog/rules.rs` (currently 923 LOC) by moving fixture construction out of rule loading; do NOT grow `hygiene/dead_tails.rs` (1,185 LOC); keep new callables CC <= 20.

      1. CANONICAL OWNERS TO REUSE (DO NOT DUPLICATE):
      - Built-in rule declarations & settings: `crates/acdd-core/src/lint/settings.rs` (`BuiltinRuleId`, `BUILTIN_RULES`, `RuleDecl`, `RuleOption`, `RuleOverride`, `RuleSettings`, `ResolvedRule`, `CommonSettings`) and `crates/acdd-core/src/lint.rs` (`ArchitectureConfig`, `ArchitectureConfig::validate`).
      - Example fixture schema & path validation: `crates/acdd-core/src/lint/rule_examples.rs` (`RuleExamples`, `RuleExampleFixture`, `RuleExampleFile`, `validate_file_list`) and `crates/acdd-core/src/path_policy.rs` (`normalize_rel_path`).
      - Lint YAML loading: `crates/acdd-core/src/config/lint_file.rs` (`parse_lint_file`, `validate_lint_file_yaml`, `architecture_from_lint_yaml`).
      - Single built-in evaluator registry (new owner): `crates/acdd-index/src/db/lint/registry.rs` keyed exhaustively by `BuiltinRuleId`, delegating to existing evaluators (`syntax.rs`, `design_depth/`, `heuristics/`, `duplicates/`, `hygiene/dead_tails.rs`, `hygiene/cycles.rs`, `hygiene/weakened_assertions.rs`, `docs_lint.rs`) without duplicating rule logic.
      - Eval & lazy embedded fixtures: `crates/acdd-index/src/db/lint/eval.rs` (`eval_rules`, `eval_single_fixture`, `populate_eval_db`), `crates/acdd-index/src/db/lint/catalog/fixtures.rs`, `crates/acdd-index/src/db/lint/heuristics/examples.rs`, and `src/format/lint.rs` (`render_eval`).
      - Metadata/catalog (fixture-free): `crates/acdd-index/src/db/lint/catalog/rules.rs` and `catalog/engine_catalog.rs`.
      - Pre-existing Clippy owner: `crates/acdd-index/src/models/details.rs`.

      2. CLOSED EDGE-CASE CATALOG & ACCEPTANCE LIST (condition -> expected observable outcome):
      - EC-1 (Exhaustive 1-to-1 Built-in Registry — AC-07): All 33 `BuiltinRuleId` variants in `BUILTIN_RULES` map to exactly one evaluator in the single registry in `db/lint/`; zero hardcoded rule-id dispatch branches remain in `eval.rs` (no cognitive-complexity special case) or `design_depth/mod.rs` (no `evaluate_builtin_rules` rule-id chain).
      - EC-2 (Single Common-Settings Application & Zero Disabled Computation — AC-06 / #1321 A1): `apply_builtin_settings` in `db/lint/mod.rs` is deleted. Registry dispatch checks `enabled()` before running any evaluator (disabled built-in rules do not execute), stamps resolved `severity` while preserving only explicit rule-specific escalations (file-length ratchet error, cognitive-complexity ceiling error, diff-changed duplicate error), and stamps resolved `invariant` (declared default or override, matching the catalog — including `dead_tails.*`, `duplicates.*`, and `syntax.weakened_assertion`, removing the hardcoded `INV-DIFF-SCOPED-LINT` literal in `weakened_assertions.rs`).
      - EC-3 (Repository-Declared Built-in Examples — AC-07 / INV-ONE-LINT-SETTINGS-LAYER): `.acdd/lint/*.yaml` can declare multi-file `fail` / `pass` / `skip` `examples:` for any built-in rule under `settings:<builtin_id>.examples`, validated through `RuleExamples::validate`; `acdd lint eval` runs them on the in-memory fixture index with the resolved settings.
      - EC-4 (Fail-Closed Unknown Rule Id & Invalid Fixture Paths — AC-07 / #1241): Declaring `examples:` for an unknown built-in rule id (or repository rule id under `settings:`) fails `acdd validate` and config load listing valid built-in ids. Any fixture path (in `path`, `files`, or `baseline_files`) failing `normalize_rel_path` (e.g. `../escape.rs`, `/abs/path.rs`, empty) fails validation AND fails closed in `eval.rs` rather than scoring under raw spelling.
      - EC-5 (All Built-in Families Evaluable In-Memory — AC-07): Multi-file `fail`/`pass`/`skip` fixtures run via `acdd lint eval` through the registry across every built-in family (syntax including `syntax.intra_crate_type_homonym` and baseline/ratchet rules, design_depth, heuristics, duplicates including `MatchType` tie order `exact` before `block` per #1453, dead_tails, cycles, and docs).
      - EC-6 (LS-005 Refined Rule Examples — AC-07 / #1231 / #1233): Ship passing `fail` / `pass` / `skip` eval examples for `syntax.intra_crate_type_homonym` and `arch.design_depth.shallow_module` proven by `acdd lint eval`.
      - EC-7 (Settings-Aware Embedded Fixtures & Not-Applicable Reporting — AC-06 / #1317 / #1325): Embedded fixtures adapt to resolved settings or report explicitly as `not_applicable` (never a false eval failure) for every accepted option value, including boundary values: cognitive limit `999` with ceiling `1000`, `guarded_types: [Invoice]`, `max_entries: 17`, `min_external_fns: 9`, `max_members`, `max_lines`, `min_literal_tests`, `min_overlap_percent`, and empty/custom `arch.language_hardcode.zones`.
      - EC-8 (Lazy Fixture Construction at Eval Seam Only — #1325): Rule loading, catalog (`--list-rules`), enforced-invariant lookup, and live lint build zero embedded fixtures; fixtures are constructed only at the `eval_rules` seam. `catalog/rules.rs` shrinks below 923 LOC.
      - EC-9 (No-DB `acdd lint eval` Parity — #1325 / #1365): `acdd lint eval` without a DB (`reader: None`) runs the exact same enabled embedded built-in examples (and `.acdd/lint/` config rules) that `acdd lint --list-rules` lists without a DB; only indexed `acdd-rule` Markdown block rules require the DB.
      - EC-10 (Disabled Built-in Rules in Eval — AC-06): A built-in rule with `enabled: false` in `settings:` is excluded from `acdd lint eval` (not evaluated, no failure), matching `--list-rules`.
      - EC-11 (Pre-existing Strict All-Targets Clippy Fix — #1453 / #1512): Moving `#[cfg(test)] mod tests` to EOF in `crates/acdd-index/src/models/details.rs` clears `clippy::items_after_test_module` under `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
      - EC-12 (Admitted W2/W3/W4 Small Doc & Test Follow-ups — #1396, #1409, #1415, #1424): Update `docs/reference/languages.md` (chain-mark & direct-conversion boundary; custom template tags vs `String.raw`; Python `\N{NAME}` & JS Annex B boundaries), restore `#[cfg(feature = "lang-rust")]` to the Rust AST metrics fixture in `tests/core/ast_contracts.rs`, assert raw engine column order `(33, 39)` without pre-sorting in `tests/query_context/selector_ergonomics.rs`, preserve persisted `doc_integrity` mismatch/path-only assertions, and sync `docs/reference/{configuration,cli,mcp-tools}.md`, `skills/acdd/`, and `website/` (`acdd validate`, `acdd docs check`, `./website/build.sh --check` green).
      - EC-13 (Hygiene, Budget & Verification Gates): Net prod LOC <= 650 (#1531); zero `>=5`-line symbol clones, `dead_tails`, `phantom_tested`, `dangling_calls`, or lint errors; `hygiene/dead_tails.rs` not grown; new callables CC <= 20; strict Clippy (`--all-targets`), scoped tests + `commitment_integrity`, `acdd lint eval`, and `/tmp/contextunity-test-*` BEFORE == AFTER green.

      3. REVIEWER CONVERGENCE RULE (binds impl_review and arch_review):
      Reviewers MUST reject ONLY for listed EC-1..EC-13 items not met or new wrong facts of the same root causes. Route any other adjacent cases to W8 `builtin-rule-eval-fixtures` (or the named post-LN-005 milestone in routing table #1530) as `deferred` notes rather than rejecting.
    - '{"approved_max_net_loc":720,"node_id":"task:builtin-rule-eval-fixtures","reason":"Round-4 supervisor budget allowance for W8 (builtin-rule-eval-fixtures), superseding #1531 (650). Candidate is at 564 net prod LOC (#1540); +70 headroom covers EC-2 member-specific phase gating across duplicates/docs/dead_tails plus EC-7 keyword/reserved-name handling in embedded_examples.rs without risking a narrow budget overrun. EC-3/EC-5 parity rows are test-only (0 net prod LOC)."}'
    - |-
      W8 (builtin-rule-eval-fixtures) Round-4 Supervisor Contract & Builder Checklist (@task:builtin-rule-eval-fixtures:build). Preserve existing candidate worktree diff in place.

      1. EC-2 CONTRACT (Member-Specific Phase Skipping vs Shared Prerequisites):
      - Rule: A member-specific phase (whose only consumer is one rule or a proper subset of the family) MUST be skipped when its consuming member(s) are disabled. A shared prerequisite (one graph/scan feeding several enabled members, or required rule-load control flow) MAY run once when any consuming member is enabled.
      - Exact member-specific phases per family (MUST be skipped when disabled) vs shared prerequisites:
        A. duplicates (crates/acdd-index/src/db/lint/duplicates/mod.rs, similarity.rs):
           - Shared prerequisites: candidate/fingerprint load & preparation (when any duplicates.* member is enabled); exact_groups / whole_symbol_duplicate_members (when duplicates.exact or duplicates.block is enabled); Git baseline lookup (already gated on duplicates.exact || duplicates.similar).
           - Member-specific phases:
             (A1) Similar/reuse scoring loop (stmt_index + similar_pool pairwise compute_statement_similarity): skip when none of {duplicates.similar, duplicates.reuse_hint, duplicates.block} is enabled (e.g. only duplicates.exact enabled).
             (A2) Block-window coalescing (coalesce_block_window_matches): sole consumer is duplicates.block; skip whenever duplicates.block is disabled.
             (A3) Reuse-hint collection/ranking (best_hint / reuse_hints): sole consumer is duplicates.reuse_hint; skip whenever duplicates.reuse_hint is disabled.
        B. docs (crates/acdd-index/src/db/lint/docs_lint.rs, catalog/rules.rs):
           - Shared prerequisites: scan_doc_metadata_claims (when any of broken_symbol_claim, stale_symbol_range, duplicate_invariant, orphan_invariant, or a repository doc_integrity rule is active); load_symbol_claim_targets_for_paths (when broken_symbol_claim or stale_symbol_range is enabled); load_all_rules deserialization/validation/seen_ids control flow (always needed to load valid active rules).
           - Member-specific phases:
             (B1) docs.stored_error (collect_stored_doc_errors SQL query on errors table): skip when docs.stored_error is disabled (and no doc_integrity rule consumes it). [Already gated; keep existing dropped-table row.]
             (B2) docs.stale_symbol_range (VerifiedSourceCache source reads & claim_line_range_mismatch in check_symbol_claims): skip when docs.stale_symbol_range is disabled (even if docs.broken_symbol_claim is enabled).
             (B3) docs.broken_symbol_claim (unmatched-claim filesystem probe & dead_doc_symbol finding construction in check_symbol_claims): skip when docs.broken_symbol_claim is disabled (even if docs.stale_symbol_range is enabled).
             (B4) docs.orphan_invariant (governs-edge SQL query on edges/nodes & orphan loop in check_duplicate_and_orphan_invariants): skip when docs.orphan_invariant is disabled (even if docs.duplicate_invariant is enabled).
             (B5) docs.duplicate_invariant (duplicate non-contract invariant loop in check_duplicate_and_orphan_invariants): skip when docs.duplicate_invariant is disabled (even if docs.orphan_invariant is enabled).
             (B6) docs.unused_arch_zone (referenced_zones walk & unused-zone LintViolation construction in load_all_rules): skip when docs.unused_arch_zone is disabled. (Also gate LintViolation construction for docs.invalid_arch_rule and docs.duplicate_rule_id when disabled while preserving their skip/continue control flow.)
        C. dead_tails (crates/acdd-index/src/db/lint/hygiene/dead_tails.rs):
           - Shared prerequisites: load_dead_tails_graph (when any of phantom_tested, unreachable, dangling_call is enabled); compute_prod_live + dead set + collect_test_reachability (shared by phantom_tested and unreachable to partition dead nodes).
           - Member-specific phases:
             (C1) Reachability & dead-node classification (compute_prod_live + collect_test_reachability + phantom_nodes/dead_tail_nodes materialization): skip when neither dead_tails.phantom_tested nor dead_tails.unreachable is enabled (e.g. when only dead_tails.dangling_call is enabled).
             (C2) dead_tails.dangling_call (collect_dangling_calls SQL query on dependencies table): skip when dead_tails.dangling_call is disabled. [Already gated; keep existing dropped-table row.]
             (C3) dead_tails.unused_public_api (collect_unused_public_api_violations): skip when disabled; and when ONLY dead_tails.unused_public_api is enabled, skip collect_dead_tails_with_root (graph + reachability + dangling) completely.
             (C4) Individual phantom_nodes vs dead_tail_nodes materialization: skip populating dead_tail_nodes when only phantom_tested is enabled, and skip populating phantom_nodes when only unreachable is enabled.
      - Required EC-2 tests: One observable regression row per member-specific phase above (A1..A3, B1..B6, C1..C4) on a mixed input that reaches the shared collector via an enabled sibling, proving the disabled phase did NOT execute (e.g. dropped SQL table for SQL-backed phases like errors/edges/dependencies, or direct canonical collector report / phase-execution observation — NOT merely asserting that the final LintViolation list omits the disabled rule ID).

      2. EC-3 / EC-5 MULTI-FILE LIVE-VS-EVAL PARITY ROWS (tests/core/arch_lint.rs):
      - Extend the positive rows for syntax.parse, docs.stored_error, and dead_tails.dangling_call to multi-file (>= 2 files) fixtures and assert live-vs-eval parity (both eval and indexed live lint emit matching violations on the same multi-file sources):
        - syntax.parse: malformed Rust in a multi-file fixture.
        - docs.stored_error: invalid acdd-rule selector (not merely invalid frontmatter) in a multi-file fixture.
        - dead_tails.dangling_call: unresolved crate-relative reference in a multi-file fixture.

      3. EC-7 KEYWORD / RESERVED-NAME GUARDED TYPES (embedded_examples.rs + tests/core/arch_lint.rs):
      - arch.design_depth.field_leak.guarded_types with `fn`, `self`, and keyword/reserved names of the fixture languages generally MUST report explicit `not_applicable` with zero eval errors (exit 0), never a false external_rust_write failure.
      - Add both `fn` and `self` rows to the existing resolved-settings matrix in tests/core/arch_lint.rs asserting `not_applicable` and zero eval errors.

      4. HYGIENE & BUDGET CONSTRAINTS:
      - Net prod LOC <= 720 (new supervisor allowance).
      - Do NOT grow crates/acdd-index/src/db/lint/hygiene/dead_tails.rs above 1,185 LOC.
      - Keep all previously verified EC-1..EC-13 invariants, strict Clippy, scoped tests, commitment_integrity, acdd lint eval, and /tmp/contextunity-test-* BEFORE == AFTER green.
    - |-
      Closed acceptance scope for W8 round-4 review (@task:builtin-rule-eval-fixtures:review.impl_review @task:builtin-rule-eval-fixtures:review.arch_review): arch_review already passed and impl_review #1540 verified all other EC-1..EC-13 items (including live/eval production behavior for syntax.parse, docs.stored_error, and dead_tails.dangling_call). Gate round-4 acceptance STRICTLY on:
      1. EC-2 contract (#1543 §1): member-specific phases A1..A3 (duplicates), B1..B6 (docs), and C1..C4 (dead_tails) are skipped when disabled, shared prerequisites remain intact, and each member-specific phase has an observable regression row on a mixed input reaching the shared collector (not merely asserting final output filtering).
      2. EC-3 / EC-5 (#1543 §2): multi-file (>= 2 files) live-vs-eval parity rows in tests/core/arch_lint.rs for syntax.parse (malformed Rust), docs.stored_error (invalid acdd-rule selector), and dead_tails.dangling_call (unresolved crate-relative reference).
      3. EC-7 (#1543 §3): guarded_types with `fn`, `self`, and keyword/reserved names generally report explicit `not_applicable` with zero eval errors, with `fn` and `self` rows in the resolved-settings matrix.
      4. No regression on previously verified EC-1..EC-13 items: net prod LOC <= 720 (#1542), hygiene/dead_tails.rs <= 1,185 LOC, strict Clippy / scoped tests / commitment_integrity / acdd lint eval / hygiene / temp-dir cleanliness green.
      Any other adjacent items or polish MUST be posted as deferred notes for AR-010 (never reject for them).
    - 'OWNER DECISION 2026-12-13 (supersedes the EC-2 parts of #1532/#1543/#1544 and the #1535/#1538/#1540 EC-2 findings): EC-2 means only (a) a disabled rule never emits findings, and (b) a family pass whose members are all disabled does not run. Shared family passes run once when any member is enabled and drop disabled members'' findings; per-member phase skipping inside shared collectors is NOT required and must be removed to keep the code simple (revert the enabled-set plumbing through duplicates/docs/dead_tails collectors and Cx; keep the registry-level filter). Reviewers must not reject for disabled-member work inside an enabled family. EC-3/EC-5 parity rows and EC-7 keyword not_applicable from #1543 still apply. Budget back to the #1531 cap: {"approved_max_net_loc":650}'
    - |-
      ARCHITECT W8 RULING on #1549 (supersedes #1543 §3 / #1544 item 3 on keyword tables; binds task:builtin-rule-eval-fixtures:build and review.impl_review):

      1. #1549 item (1) — eval skipping disabled DocFindings / RuleLoading families (CLASS A — REAL DEFECT, KEEP FIX):
         - Unconditionally calling collect_scoped_doc_findings for non-doc built-in eval fixtures violated #1546(b).
         - The current W8 working-tree fix in crates/acdd-index/src/db/lint/eval.rs (builtin_doc_inputs gating on registry::shares_document_findings / registry::reports_rule_loading, ~15 LOC) is clean and sufficient. Keep it and include one lightweight eval-ingress regression proving a non-doc built-in fixture (or all-docs-disabled config) does not run DocFindings. No per-member phase plumbing inside shared collectors.

      2. #1549 item (2) — per-language keyword vocabulary check for field_leak guarded_types (CLASS C — OVER-COMPLICATION, STRUCK):
         - Do NOT add per-language keyword/reserved-word vocabularies or rustc-compatibility checks to embedded_examples.rs or settings.rs.
         - Rationale: guarded_types is a language-agnostic list of domain type names (a Rust keyword like match/type/Self can be a valid identifier in another language), ACDD is a tree-sitter analyzer (not rustc), and acdd lint eval already exits 0 (4/4 pass) for tree-sitter-parseable names while returning explicit not_applicable via the existing 5-line declares check for unparseable/non-declared names (e.g. fn, self, app/).
         - Contract for EC-7 field_leak: keep the existing parse+declare check in eval.rs / embedded_examples.rs (reporting not_applicable when the substituted fixture cannot parse or declare the configured type, so lint eval never exits 1 on accepted config). Reviewers must NOT reject for compiler-only reserved-word semantics (type, Self, try, yield, abstract, await, match) when lint eval passes with exit 0.
    deferred_findings:
    - 'LN-005 blueprint advisory (owner: architect): (1) name the LintCategory of the four heuristic rules, reusing an existing category so the CLI/MCP --categories surface does not change; (2) W0 500 net LOC is tight given error-binding tracking for error-text-match, so re-measure after the profile declarations land.'
    - 'LN-005 #1311 G5 routing (for coordinator, planning commit on dev): AR-008 file-roles-and-test-spans Wave 0 note gains, verbatim: "Host test-role consumers adopt the closed `acdd-core` test-role vocabulary that `LN-005` introduces: the `test_role == \"test_case\"` string comparison in `src/state_bridge/code_domain/context.rs` reads the typed role instead (LN-005 blackboard #1311 G5)." Applied uncommitted in the LN-005 run worktree (docs/milestones/AR-008-canonical-file-roles-and-shared-classifiers.md) together with the ROADMAP.md LN-005 entry; both ride the next planning commit.'
    - 'LN-005 blueprint review round 3 advisories (non-blocking, owner: rule-settings-layer builder/reviewer): (1) Embedded built-in rules are ArchRuleSpec values (kind builtin, catalog/rules.rs embedded_universal_rules); once ArchRuleSpec gains the common enabled/severity/invariant type, the embedded specs must take those values from the core built-in declarations, not carry a second hardcoded default that could drift from them. (2) is_rule_id_ref derived from declaration namespaces widens recognition from arch.design_depth.* to arch.* and adds docs.* (docs.duplicate_rule_id, docs.unused_arch_zone); confirm acdd docs check stays clean on this repository''s docs after the switch (non-rule dotted tokens, per the W0 edge case).'
    - 'rule-settings-layer deferrals. (1) Owner: final documentation scan / handoff (README.md is outside rule-settings-layer owners): docs/reference/configuration.md heading ''Architectural zones, rules, design-depth, and complexity limits'' is now stale (section covers zones, rules and the settings: layer) but its slug is kept so the README.md:85 link and docs/reference/mcp-tools.md anchors resolve; rename the heading together with README.md:85 and mcp-tools.md in one change. (2) Owner: rule-sources-and-emitted-ids: index emitters still carry RULE_* id constants (design_depth/common.rs, syntax.rs); they resolve through arch.settings.rule() which panics on a non built-in id, so W6 should name ids through BUILTIN_RULES. (3) Note for builtin-rule-eval-fixtures: embedded pack fixtures are fixed to default thresholds (e.g. 16-file wide_directory, 8-fn shallow_module); a settings override of those thresholds makes the embedded fixtures stale. (4) docs.unused_arch_zone counts zones referenced only by enabled repository rules; a zone referenced only by an enabled:false rule is reported unused.'
    - 'rule-settings-layer arch_review advisories (non-blocking; owners in brackets). (A1) [builtin-rule-eval-fixtures W8] apply_builtin_settings in db/lint/mod.rs is a second application point for severity/invariant/enabled: syntax and design_depth evaluators already apply resolved values, and the post-pass re-applies them through a ''severity equals declared default'' heuristic; engine families (duplicates, dead_tails, cycles, docs, parse, weakened_assertion) rely on it alone and compute findings for disabled rules before dropping them. When the W8 registry lands, pick one application point (registry dispatch applies resolved common settings once; evaluators emit only escalation). Also the post-pass sets a finding invariant only on override, so dead_tails/duplicates findings carry no invariant while the catalog shows the declared default (INV-NO-DEAD-CODE-SHIMS); weakened_assertions.rs hardcodes INV-DIFF-SCOPED-LINT, a second copy of a declared default. (A2) [rule-sources-and-emitted-ids W6 / AR-010 S4] settings.rule(&str) and ResolvedRule::limit(&str) panic on unknown ids/options and index keeps its own RULE_* id literals (design_depth/common.rs, syntax.rs); a typo is a runtime panic, not a compile error. Prefer typed handles (&''static RuleDecl constants or a closed id enum) when W6 routes emitted ids through BUILTIN_RULES. RuleDecl.kind is a &''static str compared to ArchRuleKind::Builtin.as_str(); make it a closed enum then. (A3) [AR-010 S4] Validation of a settings entry is split between parse_settings (types, bounds, unknown ids/options) and RuleSettings::validate (unknown ids/options again, required options, at_least); the persisted-adapter path (read_policy_from_value) only runs the latter, so a persisted Names value for a count option or a 0 count resolves silently to the default. Fold all checks into one validate over RuleOverride when the crate moves. RuleSettings DerefMut exposes raw map mutation that bypasses validation. lint_file.rs adds a third copy of the WorkflowSchemaInvalid error constructor (config_schema_err; loader.rs and lint/closed_enums.rs have the same). Optional per AR-010 design 4.1: place config/lint_file.rs under lint/. (A4) [docs scan] enforced_invariant_ids counts only explicit settings invariants for engine rules while embedded-pack rules count their declared default; behavior-preserving today, but the enforced set semantics differ per rule family.'
    - 'rule-settings-layer arch_review round 2 (opus-arch-ln005-w0-2) non-blocking items. (D1) [AR-010 live-config task, INV-LINT-LIVE-CONFIG] enforced_invariant_ids keeps its config_rules signature (caller src/state_bridge/docs_domain/mod.rs is outside LN-005 owners): rules come from the caller''s live adapter while zones/settings come from the persisted metadata via resolve_architecture(conn, None). This is the same mix as before W0 (complexity.invariant was read the same way), not a new path, and the enforced set is now one derivation (enforced_set_from_rules) shared by live lint, eval and docs context. When AR-010 deletes the metadata fallback, pass the caller''s whole lint config instead of config_rules. resolve_architecture is now the only metadata read point for pulse, catalog, analyze and enforced ids, so that task has one deletion point. (D2) [AR-010 subsystem-registry / lint-contract-crate] RuleDecl NON_RULE_KEYS (docs.adrs, instructions, invariants, links, specs, workspace_config) repeats docs-domain lens and check ids owned in acdd-state (context/markdown/lenses.rs, workflow/validate/refs.rs, usecases/verify.rs). No canonical owner exists today, and drift fails loud (a new docs.* lens cited in docs would be reported as an unknown rule reference, not silently accepted). Derive the list from the registry once the docs domain declares its check and lens names, or remove the shared docs. namespace. (D3) [AR-010 lint-contract-crate] Leftovers for the crate move: RuleSettings is pub with DerefMut, so code can change the raw map without validation (only lint_file.rs merge uses it). parse_settings still looks up ids and options before RuleSettings::validate; it uses the same helpers and messages, but fold it into the one validator. Two WorkflowSchemaInvalid constructors remain (loader.rs config_schema_err and lint::schema_invalid). Place config/lint_file.rs under lint/ per design 4.1. (D4) [rule-sources-and-emitted-ids W6] The catalog has two fields for one set: disabled_rules (ids, kept for compatibility) and disabled_sources (id->source). Consider one list of {id, source} when W6 routes emitted ids through BUILTIN_RULES; settings.rule(&str)/limit(&str) panics stay as in #1321 A2. (D5) [builtin-rule-eval-fixtures W8] #1321 A1 stays open: apply_builtin_settings is a second point that applies severity, invariant and enabled.'
    - 'rule-settings-layer arch_review round 3 non-blocking (opus-arch-ln005-w0-3). (E1) [AR-010 lint-contract-crate / db/lint relocation; coordinator to name it in AR-010 text] crates/acdd-index/src/db/lint/arch.rs is 1197 prod LOC (3 below the 1200 error ceiling). W0 changes one token (spec.severity -> severity()) forced by the CommonSettings type change; LOC unchanged, so it is not larger (INV-SPLIT-ALONG-DOMAIN-SEAMS ''never larger'' holds), but the ''split whenever touched'' rule is not met. A domain-seam split of arch.rs is out of proportion for a one-token forced edit inside the W0 budget; the next task that edits arch.rs for behavior (AR-010 crate move, or LS-006 clean_type_head / is_public_by_language_default) must split it first. (E2) [W6 rule-sources-and-emitted-ids] load_checkout_adapter now also strips removed architecture:/profiles_dirs: keys when the current checkout is read for roadmap/deps; acceptable because the runtime load_adapter stays strict, but document that roadmap/deps never validate the current checkout''s lint config. (E3) [AR-010] the acdd-spec name load_ws_adapter is a pub-use alias of acdd_core::config::load_checkout_adapter; when AR-010 touches acdd-state deps, import the core name directly and drop the alias.'
    - 'rule-settings-layer arch_review round 4 non-blocking notes (neon-arch-ln005-w0-r4): (1) [W1 string-test-facts-and-classifier-rules] crates/acdd-index/src/db/lint/catalog/rules.rs::spec_category still checks spec.id.starts_with("syntax.") for ArchRuleKind::Builtin; fine for all 7 W0 embedded rules, but W1 adds duplicates.classifier_overlap (LintCategory::Duplicates) and should derive ArchRuleKind::Builtin category from RuleDecl::find(&spec.id).map(|d| d.category). (2) [W6 rule-sources-and-emitted-ids] docs.unused_arch_zone carries path="lint configuration" until W6 records declaring zone file:line; src/format/presentation_uris.rs::attach_lint_presentation_uris (out of W0 scope) runs resolve_file_path on item.path without checking existence, so once W6 records real zone locations (or guards non-path labels), MCP URIs will point to real lint files.'
    - 'string-test-facts-and-classifier-rules arch_review round-2 non-blocking advisories (neon-arch-ln005-w1-r2): (1) [W2 error-text-match-rule / future semantic sidecar] crates/acdd-index/src/models/types.rs:652 (NavigationDetails::serialize) rose in cognitive complexity from 27 to 32 (limit 20, ceiling 60; live syntax.cognitive_complexity_exceeded warn) due to the nested if-let for string_tests; flatten or extract a shared semantic-entry serializer alongside NodeSemanticDto on the next edit so it moves below 20. (2) [future typed_facts] crates/acdd-index/src/typed_facts/binary.rs is at 1,017 prod lines (+2 from 1,015, approved in #1347, cohesive); split along its domain seam (e.g. string_table codec) before larger codec additions.'
    - 'Non-blocking follow-up from W1 round 3: revisit Rust underscore-separated braced Unicode literals when the pinned tree-sitter-rust grammar is updated. The 0.21.2 escape token excludes underscores and live lint reports parse errors before the canonical decoder can receive a literal node. The settings-aware embedded fixture work remains under AC-07; do not route either item into this rejection.'
    - 'string-test-facts-and-classifier-rules arch_review round-3 non-blocking advisories (neon-arch-ln005-w1-r3): (1) [W3 language-hardcode-rule / tests/languages.rs] tests/languages.rs:170 (esc.ts) contains a literal UTF-8 emoji "😀" instead of the escaped sequence "\uD83D\uDE00", leaving the high+low surrogate join branch in ast/string_literal.rs::utf16_escape unexercised at runtime (static trace confirms utf16_escape joins \uD83D\uDE00 -> U+1F600 and rejects lone \uDE00); replace "😀" with "\uD83D\uDE00" when next updating the literal extraction matrix. (2) [W3 language-hardcode-rule / ast/string_literal.rs] hex_digits (line 139) removed the is_ascii_hexdigit() guard, so u32::from_str_radix accepts an optional leading "+" sign (e.g. \x+1 or \u{+41}) in grammars that do not lex escape bodies; restore an is_ascii_hexdigit guard if W3 requires strict rejection. (3) Round-2 #1349 advisories (models/types.rs::NavigationDetails::serialize cc=32; typed_facts/binary.rs 1,017 prod LOC) remain unchanged and not worsened in round 3.'
    - |-
      Deferred residual edge cases from W1 string-test-facts-and-classifier-rules supervisor decision (#1362, #1363, #1364 — strictly out-of-contract for W1; real W1 defects R2-1/R2-2/R2-3 stay mandatory in round 4):
      1. [W3 language-hardcode-rule] Exotic full-grammar string-literal escapes beyond W1 closed decoder contract (#1364): Python \N{NAME} named Unicode escapes (would require a Unicode name table; no new deps), Python implicit adjacent string concatenation ("a" "b"), JS/TS legacy octal escapes, \0<digit>, tagged-template String.raw semantics, and CRLF \r\n line continuations. Reason: out of W1 AC-01 classifier scope; W3 reuses crates/acdd-index/src/ast/string_literal.rs and owns ast/ + languages/, so expand only if live arch.language_hardcode matching encounters a concrete defect.
      2. [W8 builtin-rule-eval-fixtures] Settings-aware embedded eval fixtures and no-DB acdd lint eval (already assigned to W8 in LN-005 milestone spec and #1358).
      3. [W2 error-text-match-rule / future typed_facts] models/types.rs::NavigationDetails::serialize (cc=32) and typed_facts/binary.rs (1,017 prod LOC) non-blocking advisories carried from #1349 and #1359 (3).
      4. [Future tree-sitter-rust upgrade] Rust underscore-separated braced Unicode escapes (\u{1_F600}): blocked by pinned tree-sitter-rust 0.21.2 grammar (#1356, #1358; Cargo.toml protected).
    - 'Round 4 non-blocking test coverage observation: the live 66-callable matrix asserts all 264 findings via the result total, but checks suffix text only on its first 100-item page. The structural test checks eligible counts for every probe, and an independent paginated run against the candidate checked all 264 findings, including 33 suffixes with exactly 25 unlisted partners each and zero same-module findings. The live assertion could consume all pages when this matrix next changes.'
    - 'string-test-facts-and-classifier-rules arch_review round-4 non-blocking note (neon-arch-ln005-w1-r4): Round-3 advisories #1359 (1) (actual escaped \uD83D\uDE00 in tests/languages.rs) and #1359 (2) (strict is_ascii_hexdigit guard in ast/string_literal.rs::hex_digits) are closed in round 4; #1359 (3) (models/types.rs::NavigationDetails::serialize cc=32; typed_facts/binary.rs 1,017 prod LOC) remains unchanged and deferred to W2/future per #1365. One optional W2 (error-text-match-rule) hygiene note: LintIndexData::ensure_string_tests is currently the sole production owner of module-contiguous ordering (with LiteralIndex::new debug_assert!), while LintIndexData.string_tests is pub(super) and enabled_rule discards ensure_string_tests''s returned slice before callers re-read index.string_tests; if W2 adds further consumers in db/lint/, prefer returning/passing the &[StringTestFact] slice directly from ensure_string_tests (and keeping the backing field encapsulated) so the module-order invariant stays unbypassable in release builds.'
    - 'W2 non-blocking follow-ups for the relevant owners. #1365/#1369: NavigationDetails::serialize flattens the string-test branch and its file shrinks, while typed_facts/binary.rs has a net-zero field-list change; retain the previously deferred domain splits. Passing the slice returned by LintIndexData::ensure_string_tests and encapsulating the backing cache is still optional because the new reader preserves the owner and module ordering. The scratch edit-pulse run confirms the existing pulse has no heuristic evaluator path; track expanded pulse coverage with its owning AC-06/registry work. The shipped examples in this task use fixed settings, consistent with the previously routed W8 follow-up for settings-aware eval.'
    - |-
      LN-005 W2 (error-text-match-rule) non-blocking architectural advisories (neon-arch-ln005-w2):
      1. [W2 round-2 builder] Deduplicate error binding names pushed into StringTestCollector::errors (ast/error_text.rs:40) so repeated Err(e)/catch(e) clauses in one callable do not allocate duplicate Strings or repeat linear scans in renders_error.
      2. [W2 round-2 builder] When resolving impl_review W2-4 (declared match/switch arm tested subject), keep the enclosing switch/match node kind and subject field declared on StringTestSpec and compiled to u16 kind/field IDs on CompiledStringTests rather than hardcoding syntax kinds or field names in ast/string_test_facts.rs.
      3. [Pre-handoff doc scan / W3] skills/acdd/references/tool-catalog.md:42 (outside W2 scope) still lists only text_classifier under syntax rules; add error_text_match when updating skills docs.
      4. [Carry-over #1372] typed_facts/binary.rs (1,017 prod LOC, +0 delta) and models/types.rs::NavigationDetails::serialize (cc 32->29, -1 LOC) respected non-growth; retain their existing deferred domain splits.
    - 'W2 R2 non-blocking follow-ups: keep the NavigationDetails and typed-facts file splits and cache encapsulation deferred per #1365/#1369/#1377. Carry forward settings-aware eval to W8, pulse registry coverage to its owner, and skills catalog sync to the pre-handoff doc scan (#1379). The new StringTest.error_text field-leak lint advisory is warn-only (#1380). The #1378 invalid-token regression passed and same-kind fallback is explicit in the new loop; a synthetic two-descriptor regression row would protect that generalization when a profile first uses it.'
    - 'LN-005 W2 (error-text-match-rule) round-2 arch_review non-blocking notes (neon-arch-ln005-w2-r2): Round-1 finding #1378 (A1) and advisories #1379 (1)-(2) are closed cleanly in round 2. Optional future polish (non-blocking): 1. [future ast/string_test_facts.rs & languages/types/grammar.rs] arm_test''s one-level wrapper unwrap checks grammar.string_role(subject.kind_id()).is_none() and takes first_operand(subject) without checking for a single non-extra named child, so a contrived nested Rust match (match match error.to_string() { _ => other } { "ok" => 1, _ => 0 }) would unwrap the outer match_expression to its inner scrutinee; tightening to single-operand wrappers and ensuring arm_subject.is_none() || arm.is_some() in StringTestSpec::compile is worthwhile if arm_test is revisited. 2. [models/string_test_facts.rs:49] StringTests::mark_error_texts triggers one benign arch.design_depth.field_leak warn for writing POD field StringTest.error_text inside the same 52-line file (prefer keeping direct field writes over adding a pass-through setter). 3. [Carry-over #1379 (3)-(4), #1369] Retain skills/acdd/references/tool-catalog.md:42 update for pre-handoff doc scan, typed_facts/binary.rs (1,017 prod LOC, +0 net) and models/types.rs::NavigationDetails::serialize (cc 32->29, -1 net) deferred domain splits, and optional LintIndexData::ensure_string_tests slice encapsulation.'
    - 'W2 round 3 non-blocking follow-up for W8 (builtin-rule-eval-fixtures), per #1386. Grouping the conversion callee itself is outside the admitted receiver, member-object, and argument grouping positions. A live JavaScript fixture in .acdd/tmp/ln005-w2-r3-review/src/review.js records ordinary tests for (String)((err)) === "callee" and ((err.toString))() === "member-callee" within a declared catch binding, with neither counted as rendered error text. Consider those in the W8 fixture backlog and route implementation to the AST owner if admitted. Existing #1365/#1369/#1382/#1383 deferrals stand, including area-specific model/codec splits and string-test cache encapsulation. The prior arbitrary arm unwrap advisory is closed by the declared grouping path.'
    - 'LN-005 W2 (error-text-match-rule) round-3 arch_review non-blocking notes (neon-arch-ln005-w2-r3, per #1386 deferral rule): Round-2 findings #1381 (W2-R2-1 & W2-R2-2) and #1383 note 1 (arm_test ad-hoc wrapper unwrap) are closed cleanly. Optional future follow-ups routed to W8 (builtin-rule-eval-fixtures) / future polish (non-blocking): 1. [ast/string_test_facts.rs:47-56] StringTestCollector::receive can short-circuit with ''let Some(ordinal) = test else { return; };'' before calling error_text::rendered_name on rejected empty/oversized middle literals. 2. [ast/error_text.rs:82-83] rendered_name checks declared(Some(callee), spec.functions) on the raw callee rather than the ungrouped bare(Some(callee)) text (contrived ''(str)(err)'' syntax; docs/reference/languages.md accurately matches live behavior). 3. [languages/types/grammar.rs] Retain optional arm_subject.is_none() || arm.is_some() compile check from #1383 note 1 and prior non-blocking deferred items (#1382, #1383 notes 2-3: benign StringTest.error_text field_leak warn in models/string_test_facts.rs:49, skills/acdd/references/tool-catalog.md:42 pre-handoff sync, typed_facts/binary.rs & NavigationDetails::serialize deferred domain splits, optional ensure_string_tests slice encapsulation).'
    - 'W2 round-four deferred documentation follow-up for W8 under #1394. In docs/reference/languages.md:47, qualify the chain-mark description: a shared middle literal merges receiver marks when both operators have the same form and the first operator admitted the middle as its right operand. Across forms the facts have independent marks, as the normal == "i" in str(err) regression row shows. Also make the existing direct-conversion boundary explicit for readers: a test of text assigned to another local has no error-text mark. The candidate behavior matches #1393. The grouped-callee and model, codec, and cache advisories are already tracked in #1365, #1369, #1382, #1383, #1388 and #1390.'
    - 'LN-005 W3 non-blocking follow-ups. LS-006 owns precision and remediation after validating usage context. The exact-value baseline is mixed: genuine grammar node names and path-separator handling, plus ordinary JSON/data keys such as "path" and "target". Do not weaken the current equality criterion or use allow.yaml to reduce the count. W8 retains the existing settings-aware and no-index fixture work from #1365. #1359 is already covered by the current candidate''s inherited strict hex-digit guard and actual TS surrogate-pair test. #1365''s Rust underscore Unicode escape remains pinned-grammar work. JS \0<digit> cases that produce control characters do not match the vocabulary and remain advisory. Add the modularity cross-reference when reconciling the docs; the implementation overview is documented in indexing.md.'
    - |-
      W3 (language-hardcode-rule) arch_review non-blocking advisories (neon-arch-ln005-w3):
      1. [crates/acdd-core/src/lint.rs + config/lint_file.rs + config/loader.rs — route to W4/W8/AR-010 where lint.rs is in scope] ArchitectureConfig::validate() does not currently call self.settings.validate_zones(&known_zones) because lint.rs is outside W3 admitted scope (TASK_SCOPE_CONFLICT with W4/W8); validate_zones runs in architecture_from_lint_yaml (single production YAML merge path). When lint.rs is next in scope, move self.settings.validate_zones(&known_zones)? into ArchitectureConfig::validate() (matching its doc comment and covering read_policy_from_value + direct callers), have validate_lint_file_yaml validate standalone parsed.settings via RuleSettings::from(parsed.settings).validate()? (mirroring standalone parsed.rules), and format empty known_zones as "(none)" instead of a trailing space.
      2. [.acdd/lint/zones.yaml — route to LS-006] shared_indexer appropriately excludes languages/** and per-language linkers; LS-006 also targets shared helpers under crates/acdd-index/src/languages/support/ (e.g. value_flow_core.rs) and may add crates/acdd-index/src/languages/support/** to shared_indexer when remediating it.
      3. [tests/query_context/selector_ergonomics.rs + db/lint/mod.rs — route to W8 / polish] Consider adding an explicit in-memory assertion that docs.unused_arch_zone treats a zone referenced only by arch.language_hardcode.zones as used (already verified live via acdd lint --categories docs --rule docs.unused_arch_zone = 0), and optionally share one VerifiedSourceCache across evaluate_arch_rules and collect_heuristic_violations in db/lint/mod.rs.
    - |-
      Supervisor W3 (language-hardcode-rule) round-2 deferred triage record (neon-supervisor-ln005-w3; owner-delegated). Real AC-02/AC-03/AC-06/no-N+1 defects from #1400/#1401 stay mandatory in round 2 (G1-G7); the items below are explicitly deferred to named owners and MUST NOT block W3 round 2:

      1. [W4 selector-facts-and-edge-kinds] Fold self.settings.validate_zones(&known_zones)? into ArchitectureConfig::validate() in crates/acdd-core/src/lint.rs, remove the three call-site validate_zones calls in config/lint_file.rs, config/loader.rs, and db/lint/catalog/rules.rs, and validate standalone parsed.settings directly in validate_lint_file_yaml (#1402 #1). Reason: crates/acdd-core/src/lint.rs is outside W3 admitted scope (TASK_SCOPE_CONFLICT with W4/W7/W8). W3 closes #1400 W3-5 at all three production merged/persisted boundaries inside W3 scope (architecture_from_lint_yaml, read_policy_from_value, resolve_architecture) without introducing dead wrapper shims, and formats empty known_zones as "(none)".

      2. [Future dependency/Unicode-table decision; W8 builtin-rule-eval-fixtures for boundary docs] Python \N{NAME} named Unicode escapes (#1400 W3-3, #1365/#1372). Reason: Complete decoding requires the ~150k-entry UCD name table or a new crate dependency, and Cargo.toml is a protected path. Owner-delegated supervisor decision: do not touch Cargo.toml or embed a partial fake lookup table; keep \N untouched in the closed W3 decoder contract.

      3. [Future JS Annex B work; W8 builtin-rule-eval-fixtures for boundary/fixture docs] JS Annex B deprecated sloppy-mode legacy octal escapes (\144, \0<digit>; #1400 W3-3, #1399, #1365/#1372) and arbitrary user-defined JS/TS tagged template functions (customTag`...` outside standard String.raw). Reason: Legacy octal escapes are forbidden in strict mode, ES modules, classes, TypeScript, and template literals; accurate Annex B handling requires strict-mode/module scope tracking and <= 0o377 splitting beyond the shared literal decoder seam (Python octal via octal_escapes=true and JS/TS \0 NUL remain supported), and arbitrary custom template tags cannot be evaluated statically.

      4. [W8 builtin-rule-eval-fixtures] Previously routed W8 follow-ups carried forward unchanged: settings-aware embedded eval fixtures and no-DB acdd lint eval (#1365/#1372/#1399), #1396 W2 chain-mark and direct-conversion doc qualification in docs/reference/languages.md, optional explicit in-memory assertion that docs.unused_arch_zone treats a zone referenced only by arch.language_hardcode.zones as used (#1402 #3; already verified live = 0), and docs/architecture/modularity.md cross-reference if not added in W3 (#1399, or pre-handoff doc scan).

      5. [LS-006] Exact-value baseline precision / lexical collisions on ordinary JSON or data keys such as "path" and "target" (#1399 — do not weaken exact equality or add allow.yaml entries) and optionally adding crates/acdd-index/src/languages/support/** to shared_indexer during remediation (#1402 #2).

      6. [Future tree-sitter-rust upgrade / future typed_facts work] Rust underscore-separated braced Unicode escapes \u{1_F600} (blocked by pinned tree-sitter-rust 0.21.2 grammar, #1356/#1358/#1365/#1372/#1399; Cargo.toml protected) and NavigationDetails::serialize (cc=32) / typed_facts/binary.rs (1,017 prod LOC) domain splits (#1359 (3), #1365/#1372/#1396; outside W3 scope). Note #1359 (1)-(2) were already closed in W1 round 4 (#1369, #1399).
    - '{"summary":"W8 follow-up from W3 round-two review","items":[{"path":"tests/query_context/selector_ergonomics.rs","message":"The same-line fixture sorts its collected rows before asserting order. The independent CLI replay proved the engine returns columns 33 and 39 in that order. When reorganizing fixtures, assert the order on the raw result."},{"path":"crates/acdd-index/src/ast/string_literal.rs","message":"The scratch fixture also covered parenthesized and computed spellings of the standard raw tag. Boundary documentation or fixture work can consider these forms separately from the direct member callee required by G3."}]}'
    - |-
      W3 (language-hardcode-rule) round-2 arch_review non-blocking decisions & deferrals (neon-arch-ln005-w3-r2):
      1. [AR-010 / LS-006 / LS-007 — extending #1330 E1] Decision on oversized files touched mechanically without splitting: crates/acdd-index/src/db/lint/arch.rs (1196 -> 1197 prod lines, +1 net: `column: None,` at line 155 for G4 + `index` arg at line 1189 for G6) and crates/acdd-index/src/db/lint/hygiene/dead_tails.rs (1187 -> 1189 prod lines, +2 net: two `column: None,` struct-literal fields at lines 1144 and 1166 for G4) are DEFERRED (non-blocking) for W3 round 2. Rationale: both edits are strictly mechanical forced field initializers mandated by #1405/#1406 G4/G6 (budgeted in #1403 at ~+17..19 LOC across db/lint/, with #1405 forbidding speculative refactors), introduce zero new behavior, remain below the 1200 error ceiling (WARN only, 0 errors), and both files are classified `file domain oversized_callables` (`arch.rs`: `run_ast_pattern_rules_on_files` cc=60, `eval_must_implement` cc=35, `eval_forbid_cycles` cc=34, `eval_dependency_rule` cc=23; `hygiene/dead_tails.rs`: `wire_indexed_callbacks_and_unresolved_receivers` cc=111, `load_dead_tails_graph` cc=59, `seed_manifest_entrypoints` cc=48, `load_dead_tails_nodes` cc=37, `compute_prod_live` cc=36). Per INV-SPLIT-ALONG-DOMAIN-SEAMS, remediating `oversized_callables` requires decomposing those pre-existing high-CC callables rather than mechanical slicing. #1330 E1 already routes `arch.rs` to AR-010 / LS-006 (note only 3 lines remain before the 1200 ceiling — next behavioral edit MUST decompose first); this extends that obligation to `hygiene/dead_tails.rs` routed to AR-010 / LS-007.
      2. [W8 task:builtin-rule-eval-fixtures] crates/acdd-index/src/ast/literals.rs:34-36 (`StringRole::DocAttribute`): `node.named_child(0)` includes comment extras (unlike `holds_only_literal`, which filters `!c.is_extra()`), so an attribute with a leading comment like `#[/* comment */ doc = "function_item"]` would not skip. Filter `!c.is_extra()` when next touching `ast/literals.rs` or in W8.
    - '{"summary":"W8 fixture and documentation follow-up from the W3 round-three review","items":[{"path":"tests/core/ast_contracts.rs","message":"The new settings-only test now carries the lang-rust attribute that previously guarded the Rust AST metrics fixture. Return the guard to the Rust fixture and let the settings-only test run independently of Rust. The current core harness still enables Rust through its self dev-dependency, including under --no-default-features, and the scoped run passes."},{"path":"docs/reference/languages.md","message":"Clarify the existing W8 custom-tag boundary. The decoder special-cases the declared direct String.raw member tag. Other tagged templates follow the ordinary literal-fragment path, without evaluating the tag''s behavior. The reference currently says other template tags are not decoded."}]}'
    - 'W4 arch_review non-blocking advisories: (1) crates/acdd-index/src/languages/mod.rs::emits_visibility cleanly moves the visibility-default seam out of db/lint/arch.rs into languages/, but still matches on language-id strings; consider promoting it to a LanguageProfile trait method or profile metadata when next touching profiles. (2) crates/acdd-index/src/db/lint/arch.rs:225 compares src.kind == "impl" against IndexedNode.kind: String; consider using NodeKind::Impl.as_str() when next touching arch.rs.'
    - '{"summary":"W8 fixture follow-ups from W4 independent implementation review","items":["Cover registration-derived entrypoint categories in live-edit parity fixtures. On the FastAPI hello-to-helper call, live edit emitted a symbol-filtered control rule and missed the equivalent http_route rule. W4 finding F1 requires lint/eval parity. This separate live-edit coverage can build on that projection.","After W7 adds symbol-scoped ast_pattern evaluation, add a parity row for a node-fact predicate on an AST match. W4 already uses the shared matcher in live edit; the batched persisted/eval AST path currently evaluates the file prefilter only. W7 owns the symbol-scoped behavior."]}'
    - '{"summary":"W8 coverage follow-up for the W4 selector fixes","items":[{"path":"crates/acdd-index/src/db/lint/docs_lint.rs","message":"The round-two matrix covers a matched document and a mismatched function in eval. The persisted CLI smoke check also confirmed that the function-only selector leaves the malformed block under docs.stored_error and that a path-only selector still claims its finding. Preserve those persisted assertions when extending the existing W8 fixture matrix."},{"path":"crates/acdd-index/src/db/lint/eval.rs","message":"The FastAPI positive and negative fixtures isolate registration. A fixture where the same node has both an intrinsic entrypoint category and a graph registration would pin their shared precedence in eval. Carry forward the separate live-edit registration and post-W7 AST predicate coverage from note #1423."}]}'
    - '{"summary":"W8 fixture follow-ups carried forward from #1428","items":["Extend live parity fixtures for registration-derived entrypoints and intrinsic-versus-registration precedence (#1423/#1424).","Add symbol-scoped AST predicate parity once W7 owns batched symbol matching (#1423).","Carry persisted doc_integrity mismatch/default diagnostic and precedence cases into the built-in fixture matrix (#1424).","Track the existing visibility dispatch and raw impl-kind cleanup as adjacent advisories (#1421); AR-010 remains the owner of the planned crate extraction (#1318)."]}'
    - '{"summary":"W8 built-in rule fixture follow-up from W5 round 2","items":["Carry forward #1429. In a separate fixture from the W5 node-fact target check, cover whether the pre-existing must_implement unresolved-name fallback honors target decorators and languages. The W5 change guards the target node-fact predicates."]}'
    - 'AR-009 design-depth follow-up from W5 arch_review: crates/acdd-index/src/models/types.rs has pre-existing oversized callables (NavigationDetails::serialize cc=29, NodeSemanticEntry::ingest cc=22) plus pre-existing field_leak on Node.native_semantic (line 234) and text_classifier/classifier_overlap on is_test (line 1004). W5 only needs to avoid crossing max_file_prod_lines (1000) by placing the new detail-key projection in models/details.rs; simplifying the pre-existing oversized callables belongs to AR-009.'
    - '{"summary":"W8 follow-ups from the final W5 review","prior":[1429,1431],"items":["Carry registration-derived entrypoint and doc_integrity fixture follow-ups forward under W8.","Cover the pre-existing must_implement unresolved-name behavior for decorators and languages in a separate W8 fixture. The W5 details_keys guard is independently verified.","Use W7''s symbol-scoped AST matching seam for the deferred parity fixtures. Retain the existing AR-010 ownership of crate relocation."]}'
    - '{"summary":"W8 follow-ups surfaced by W6 implementation review","items":["Carry the #1450 settings-aware built-in evaluator, single dispatch owner, and no-database eval fixture work into W8.","When extending duplicate fixtures, check tied groups after the new MatchType ordering. The previous string comparison placed block before exact, and the new variant declaration orders exact before block. Existing focused query coverage passes.","Strict library Clippy passes. The broader all-targets lint independently reports the pre-existing items_after_test_module error at crates/acdd-index/src/models/details.rs:182. The W6 candidate has no diff to that file. Carry this to the integration checks or its owner."],"context":"The baseline and candidate each list 31 active and two default-disabled built-ins. The candidate verifies all 33 existing declarations by round-trip and ordinal equality. #1450 says 34."}'
    - |-
      W8 (builtin-rule-eval-fixtures) adjacent position cases. Not W6 rejection items.

      quoted_key copies only the character after a backslash. The closed escaped-quote row passes ("say \"hi\"" and doubled single quotes in positions.rs). A YAML \u escape does not: serde decodes "api\u003Aedge" and "\u0072ules" to api:edge and rules, and the scanner falls back to the enclosing zones line or base_line instead of the exact key or dash. A tab after a sequence dash (-\tid:) is not is_dash, which only accepts "- ". Neither spelling is in the #1455 rows (escaped quotes, literal colons inside quotes, compact/indented/dash-alone with spaces).

      #1460 items not carried into this rejection: those escapes; a missing arch_lint lint-finding assertion for same-line flow (catalog source, unmatched warning, disabled source, and the duplicate message already assert .acdd/lint/flow.yaml:3, and push_config_rules reads that same rule_sources map); root-flow Markdown lines, which ast_contracts.rs already asserts at fence_line+1. Do not treat those as open defects.
    - '{"summary":"W6 round 4 deferred follow-ups","items":[{"target":"W8 builtin-rule-eval-fixtures","message":"Carry the previously deferred settings-aware fixtures and evaluator ownership work (#1453), plus escaped YAML code-point keys and tab-separated dashes (#1462). Those cases are outside the round-4 acceptance decision."},{"target":"Integration or W5 owner","path":"crates/acdd-index/src/models/details.rs","message":"The W5 items_after_test_module diagnostic from strict all-targets Clippy is a known issue on an untouched path, recorded in #1453 and deferred by the round-4 brief."}]}'
    - '{"summary":"W6 round 5 deferred follow-ups","items":[{"target":"Integration or W5 owner","path":"crates/acdd-index/src/models/details.rs","message":"The pre-existing all-targets Clippy items_after_test_module diagnostic on this untouched path remains deferred under #1453 and #1469. Workspace library and binary Clippy with all features and -D warnings passed in round 5."},{"target":"W8 builtin-rule-eval-fixtures","message":"Retain previously deferred settings-aware built-in fixture and evaluator ownership work (#1453), plus escaped YAML code-point keys and tab-separated dashes (#1462)."}]}'
    - '{"summary":"W6 review deferrals","items":[{"target":"W5 owner or integration review","path":"crates/acdd-index/src/models/details.rs","message":"Carry the pre-existing all-targets Clippy items_after_test_module failure from W5 (#1453, #1473). The candidate has no diff on that path. Strict all-feature Clippy for workspace libraries and binaries passed in this review."},{"target":"W8 builtin-rule-eval-fixtures","message":"Carry the evaluator/fixture ownership follow-ups from #1453 and #1473. The adjacent tab-separated dash spelling from #1462 is rejected by the current serde_yaml lint loader at line 2, column 2. The earlier Unicode-escape cases now pass the W6 position and loader matrices."}]}'
    - 'W6 arch_review r2 non-blocking deferred notes: (1) In crates/acdd-core/src/lint/positions.rs Parser::next_event, reusing a scalar anchor name on a later YAML_SEQUENCE_START_EVENT or YAML_MAPPING_START_EVENT does not remove the stale entry from self.anchors; non-blocking because serde_yaml rejects collection aliases as string section/zone keys and item_lines() only inspects item.line. (2) Pre-existing clippy::items_after_test_module in crates/acdd-index/src/models/details.rs:182 (out of W6 scope, from W5) fails acdd-index --all-targets clippy while --lib --bins passes cleanly.'
    - '{"summary":"W6 implementation review deferrals","items":[{"owner":"W5 owner or integration review","path":"crates/acdd-index/src/models/details.rs","message":"Carry the pre-existing all-targets Clippy items_after_test_module diagnostic from W5 (#1453, #1481). The candidate leaves that file untouched. Strict workspace library and binary Clippy with all features passed."},{"owner":"W8 builtin-rule-eval-fixtures","message":"Carry the settings-aware fixture and evaluator ownership work and duplicate-group tie ordering from #1453 and #1481. For additional YAML coverage, consider scalar anchors shadowed by collection anchors. The position owner retains the earlier scalar in that case. The reviewed configuration seams require scalar mapping keys, and the sequence-item path keeps the alias event line."}]}'
    - '{"summary":"W8 follow-ups carried forward from #1493/#1494","items":[{"owner":"builtin-rule-eval-fixtures","message":"Registration-derived entrypoint parity in live edit remains the W8 fixture case from #1423/#1424. W7 symbol and node-kind fixtures and the independent Rust, Python, and TypeScript live-pulse checks cover the owned path."},{"owner":"builtin-rule-eval-fixtures","message":"Keep settings-aware built-in eval and no-DB eval fixture work in W8 per #1453/#1489. The previously identified items_after_test_module in models/details.rs and emits_visibility follow-ups remain outside the W7 remediation. Regex and type-aware AST matching remain outside the W7 contract."}]}'
    - '{"summary":"W8 fixture follow-up from W7 round 3","items":[{"path":"crates/acdd-index/src/db/lint/ast_pattern.rs","message":"A same-line repeated identical call (fn f() { foo(); foo(); }) produces one published finding in candidate persisted lint and live edit even though the matcher spans are distinct. The baseline persisted lint at 50759b24 also publishes one finding for the equivalent scalar pattern, so this is existing output deduplication and does not block #1504. If W8 adds an occurrence-count fixture, keep exact-span composition distinct from the final finding identity."}]}'
    - '{"owner":"builtin-rule-eval-fixtures","summary":"W8 follow-up outside the W7 round-4 acceptance boundary","items":[{"path":"crates/acdd-index/src/models/details.rs","message":"The already-triaged #1488 items_after_test_module error at line 182 reproduces on strict acdd-index all-targets Clippy. Strict index library and the W7 test targets pass. Keep this existing error outside W7''s diagnostic repair."}]}'
    - |-
      W8 arch_review (neon-arch-ln005-w8) non-blocking deferred notes (routed to AR-010 per #1530):
      1. crates/acdd-index/src/db/lint grew from 15 to 16 source entries by adding registry.rs (explicitly placed at db/lint/registry.rs by #1532/#1533), triggering warn-only arch.design_depth.wide_directory (max 15). Group/extract db/lint modules under AR-010 (acdd-lint crate extraction & db/lint cleanup).
      2. crates/acdd-index/src/db/lint/eval.rs (Target::Builtin arm) runs docs_lint::collect_scoped_doc_findings and rules::load_all_rules on the in-memory fixture DB even for non-docs.* built-in rules; negligible cost in-memory, can be gated to docs.* rules during AR-010 cleanup.
    - 'W8 impl_review adjacent note (non-blocking, owner builtin-rule-eval-fixtures). skills/acdd/references/tool-catalog.md still only names acdd lint eval and does not describe settings: examples, not_applicable embedded fixtures, or no-db parity. configuration.md, cli.md, and website/pages/lint_writing_docs_and_rules.md.in already state that behavior, and mcp-tools.md cites those pages. #1534 already defers the db/lint wide_directory warning and non-docs eval doc collection to AR-010.'
    - 'W8 builtin-rule-eval-fixtures, round 2 follow-up. The pre-W8 language-hardcode evaluator treats every in-memory fixture file as inside its configured zones, including repository-declared examples. This also applies when zones is empty or a fixture path falls outside every configured glob. The documented convention predates this candidate. If fixture authors need to verify live zone-selection parity, track that separately from EC-7''s embedded-fixture applicability requirement. The pre-existing test clone in tests/core/arch_lint.rs:3993 and tests/query_context/live_edit_pulse.rs:2123 is outside the W8 diff. Prior adjacent notes #1534 and #1536 remain routed as recorded.'
    - |-
      W8 arch_review round 3 (neon-arch-ln005-w8-r3) non-blocking deferred notes (routed to AR-010 per #1530):
      1. crates/acdd-index/src/db/lint/eval.rs (populate_eval_db): resolved_edge_paths passed to prepare_dependencies hashes node IDs (stable_hash64(e.src)/stable_hash64(e.dst)) unconditionally instead of cross-file endpoint file paths ((src_path != edge.path).then(|| stable_hash64(src_path))) as PreparedGraph::new does in db/writer/graph_persistence.rs:88-96. No current lint evaluator reads target_path_hash on resolved dependency rows (dead_tails::collect_dangling_calls queries resolution='unresolved' only), so zero impact on EC-1..EC-13; align with PreparedGraph::new under AR-010.
      2. crates/acdd-index/src/db/lint/mod.rs: when LintCategory::Docs is requested with all built-in docs rules disabled and no DocIntegrity arch rules, doc_kinds is empty but collect_scoped_doc_findings still runs scan_doc_metadata_claims; guard need_doc_findings with !doc_kinds.is_empty() under AR-010.
    - |-
      W8 arch_review round 4 (neon-arch-ln005-w8-r4) non-blocking deferred note (routed to AR-010 per #1530):
      1. crates/acdd-index/src/db/lint/eval.rs:383 calls crate::pipeline::extract_source_facts while pipeline/ calls crate::db, creating a two-way module dependency between db/ and pipeline/ inside acdd-index (file-level cycles=0 and ADR 0001 crate DAG intact; introduced via round-3 extended scope #1538(2) to reuse extract_typed_source_with_digest). Move the pure source-to-TypedFacts extraction helper below both pipeline/ and db/lint/ during AR-010 (acdd-lint crate extraction).
    - 'W8 round 4, owner AR-010. The changed-scope lint run has 96 warnings and zero errors. The registry''s family query shares_document_findings (registry.rs:102) trips the generic pass-through advisory. Revisit the module/interface layout under AR-010 alongside the existing #1534 design-depth warning. Keep the previously deferred dependency endpoint hash alignment (#1539) and other adjacent cleanup in their existing routes.'
    - 'W8 builtin-rule-eval-fixtures, round 5. Owner AR-010. The registry family predicate reports_rule_loading adds one warn-only pass-through advisory alongside shares_document_findings already tracked in #1548. Revisit the two predicates together during the lint module extraction. The registry module header says a disabled rule is never evaluated. Align that wording with #1546, which allows work inside an enabled shared family and requires suppression of disabled findings. The accepted family gate and its tests passed.'
    - '{"summary":"Carry forward owner-approved LN-005 deferrals","items":[{"owner":"LN-006","message":"Carry #1530 selector parity routing for registration-derived entrypoints in live edit. The current runtime and eval use the shared category projection for covered cases."},{"owner":"AR-010","message":"Carry #1530, #1547 and #1548 for lint contract extraction and adjacent cleanup, including pre-existing same-line emitted finding dedup (#1505), uncommon YAML anchor shadowing (#1489), and the source extraction dependency seam. Class C diagnostic detail and per-member shared-collector work stay non-blocking under #1546 and #1551."},{"owner":"AR-008","message":"Use the AC-03 baseline in #1407 for canonical file roles and structural classifier remediation."},{"owner":"LS-006","message":"Use the shared_indexer baseline in #1407 for language knowledge remediation. Keep non-admitted literal grammar cases under the language/toolchain owners referenced by #1365 and #1404."}]}'
    - '{"summary":"Carry forward the existing LN-005 deferral routes at integration review revision 4","references":[1530,1551,1557],"items":[{"owner":"LN-006","message":"Registration-derived entrypoint selector parity in live edit and precedence in eval, per #1530."},{"owner":"AR-008","message":"Canonical file roles and classifier remediation using the #1407 baseline."},{"owner":"LS-006","message":"Profile vocabulary and literal-extraction boundaries, plus shared-indexer hardcode remediation using the #1407 baseline."},{"owner":"AR-009","message":"Existing oversized semantic/fact callables and the typed-facts codec split, per #1530."},{"owner":"LS-007 / AR-010","message":"Existing dead-tails decomposition. AR-010 also owns lint extraction and related cleanup, including same-line emitted finding dedup, uncommon YAML anchor shadowing, source-cache sharing, and registry pass-through advisories per #1530, #1547, #1548, and #1552."}],"notes":"The proportionality rulings in #1546, #1550, and #1551 remain in force. No new blocking finding on the integrated tree."}'
  metrics_summary:
    decisions_count: 74
    deferred_findings_count: 53
    failed_traces: 3
    passed_traces: 143
    task_receipts_count: 9
    tasks_cancelled: 1
    tasks_completed: 9
    tasks_total: 10
    total_claims: 152
    total_review_cycles: 5
    total_traces: 150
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
target: 'Introduce one shared lint settings layer: built-in rule settings declarations (closed id set, category, common enabled/severity/invariant defaults, named options with type, default, and bounds) owned by acdd-core, one settings mapping in .acdd/lint/*.yaml keyed by built-in rule id resolved and validated by one resolver at configuration load, repository rule entries (.acdd/lint and acdd-rule blocks) carrying the same common settings type with the same validation, every built-in evaluator, analyze, the live edit pulse, eval, and the catalog reading resolved values, the catalog showing effective values and override sources in CLI/MCP and human output, documentation rule-reference recognition derived from the built-in declarations, and the complexity, design_depth, disabled_rules, and unused_public_api keys removed with fail-closed migration hints, this repository''s lint configuration migrated, and a CHANGELOG migration note'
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
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:rule-settings-layer.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w0
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 46bb41f8b1e251e04ad63d5925eca06c9c30752b
  committed_oid: 3a1c272a5a16412c96f943be33b73ac59700bcd5
  accepted_at: 2026-12-13T00:14:55.255Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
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
target: Have each supported language profile declare its string-literal forms independently of its string-test calls, operators, and optional match or switch arm forms, expose one canonical AST string-literal decoder reused by Rust string unquoting and later rules, collect bounded per-callable string-test facts with zero-allocation compiled matching without growing ast/visitor.rs, persist them natively through the typed-facts binary codec and boundary projections, load them once per lint run via LintIndexData with owning-module identity and one shared generated-path predicate, and ship the text-classifier and duplicate-classifier rules in one db/lint heuristics module with settings declarations, catalog entries, fix hints, and failing and non-finding examples in at least two languages proven by acdd lint eval and all-category live lint across Rust, Python, and TypeScript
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
extended_scope:
- path: crates/acdd-index/src/db/writer/cache/tests.rs
  reason: Bumped LOCAL_FACTS_BINARY_MAGIC (\x06 -> \x07) for native string-test facts in NodeSemanticEntry (#1342 item 1); the writer cache seam test pins the current magic and must reference the bumped constant and reject \x06.
depends_on:
- rule-settings-layer
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:string-test-facts-and-classifier-rules.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w1
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 9ad8ae98f383320c6e0e1c098a67438dc3886fd2
  committed_oid: 2d3ac202d5822079ff2fd848990b255d87ac1e2f
  accepted_at: 2026-12-13T03:38:29.356Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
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
target: Have each supported language profile declare its error-to-text conversions and error-binding forms, mark string-test facts whose receiver is error text rendered from an error binding, and ship the error-text-match rule in the built-in rule pack with catalog entry, fix hint, and pass/fail examples in at least two languages proven by acdd lint eval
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
depends_on:
- string-test-facts-and-classifier-rules
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:error-text-match-rule.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w2
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 140a3062e53491ded4e1a420316fbcf90480bf3d
  committed_oid: dac07088838aad1d6e044bc3fd26ee5ba9b49653
  accepted_at: 2026-12-13T05:38:58.462Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `2` | **Budget**: `~280` net prod LOC. Split from the string-test task to keep both budgets honest (blackboard #1308). Extends the typed string-test fact on `NodeSemanticEntry`, its `typed_facts` binary codec, and the `heuristics` module and single-load cache from `string-test-facts-and-classifier-rules`. Rule id: `syntax.error_text_match`.

### task: language-hardcode-rule

```yaml
task_ref: language-hardcode-rule
target: Add a language-hardcode rule, configured through a declared-zone option in the settings layer, that reports string literals in those zones equal to a loaded grammar node kind, keyword, language id, or profile-declared syntax token, with catalog entry, fix hint, and pass/fail examples; configure the shared indexer modules as its zones in this repository and record the per-rule baseline of all four heuristic rules in the receipt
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
extended_scope:
- path: crates/acdd-index/src/db/source.rs
  reason: Expose VerifiedSourceCache::read_with_digest to eliminate N+1 per-file digest SQL queries (#1400 W3-6)
depends_on:
- error-text-match-rule
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:language-hardcode-rule.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w3
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 429f8d1ac865a0b296caa7478338408cd4cdbb3a
  committed_oid: 5e4102e750356afac5fdb388b1aac47ff5a6535b
  accepted_at: 2026-12-13T07:32:36.116Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `3` | **Budget**: `~350` net prod LOC. The zone set is a rule option, not a zone schema change, so zone declarations and their consumers are unchanged. String literals are found and decoded through the profile string-literal declarations and canonical AST literal decoder that `string-test-facts-and-classifier-rules` introduces (usable independently of string-test declarations). Rule id: `arch.language_hardcode`.

### task: selector-facts-and-edge-kinds

```yaml
task_ref: selector-facts-and-edge-kinds
target: Give edge kinds, edge confidences, node kinds, test roles, and entrypoint categories one closed fact vocabulary owned by acdd-core contracts and used directly by the index producers, models, and lint selectors (the index names are the core types, defined there or re-exported from there; the LintEdgeKind and LintEdgeConfidence mirrors and any parity test are deleted), extend rule selectors with node kind, visibility, test role, and entrypoint category predicates validated by the selector validation owner, expose all persisted edge kinds to rules, and name edge kinds in lint queries through the edge-kind type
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
extended_scope:
- path: CHANGELOG.md
  reason: auto:lazy_scope
- path: crates/acdd-index/src/db/writer/ingest.rs
  reason: auto:lazy_scope
depends_on:
- language-hardcode-rule
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:selector-facts-and-edge-kinds.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w4
  claim_revision: 1
  contract_revision: 1
  candidate_tree: d5e5ff2bcd5939eb392a30164cf0c5434830e35a
  committed_oid: 146c6e5f1f277a5914c10d50931e854f39547cda
  accepted_at: 2026-12-13T09:09:01.442Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `4` | **Budget**: `~430` net prod LOC (blackboard #1307 F1; re-measured after moving details keys to their own task, #1311 G2; +50 for owner decision D-4, blackboard #1318: the wire-name vocabulary moves out of `crates/acdd-index/src/models/tags.rs` into one `acdd-core` contracts owner, which nets near zero, and deleting the core mirror and its parity check offsets most of the re-pathed index imports). Owner decision D-4 (2026-12-12, blackboard #1318) replaces the earlier "core mirror plus index parity test" plan: there is one vocabulary owner and no mirror, so no parity test is needed. Index-only tags that rules never select (coverage status, reference kind, language id) stay in the index. If re-pathing the index consumers pushes the honest estimate past `~450`, split the edge/node-kind move into its own task before the selector predicates and say so on the blackboard. Lint queries name edge kinds through the edge-kind type instead of string literals (the `contains` literal in the homonym query, blackboard #1231). The host `test_case` literal in `src/state_bridge/code_domain/context.rs` is outside this milestone's owners; `AR-008` adopts the core test-role vocabulary there.

### task: details-key-selector

```yaml
task_ref: details-key-selector
target: Give persisted details keys one closed vocabulary in the acdd-core fact vocabulary owner that selector-facts-and-edge-kinds introduces, make the index NodeDetailKey names come from that owner (defined there or re-exported, with no second list and no parity test), and add a details-key selector predicate that the selector validation owner checks, so acdd validate, .acdd/lint loading, and acdd-rule block parsing fail closed on an unknown key listing the valid keys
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
depends_on:
- selector-facts-and-edge-kinds
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:details-key-selector.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w5
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 9e892bc99ab9f555d6270d0904ab9e9380e82a0f
  committed_oid: 3b753e731bf6d5326325bab1c6b11adb0c001f47
  accepted_at: 2026-12-13T10:32:48.106Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `5` | **Budget**: `~200` net prod LOC (split from `selector-facts-and-edge-kinds`, blackboard #1311 G2; +20 for re-pathing the key names under owner decision D-4, blackboard #1318). The details-key names move to the `acdd-core` fact vocabulary owner; the index keeps its typed decoding of each key's value in `crates/acdd-index/src/models/details.rs`, and existing `NodeDetailKey` call sites keep compiling against the shared names instead of a mirrored list. `AR-010` removes only leftovers of this move.

### task: rule-sources-and-emitted-ids

```yaml
task_ref: rule-sources-and-emitted-ids
target: Record each repository rule's declaring file and exact start line (and zone key start lines) for .acdd/lint/*.yaml and acdd-rule blocks in block and flow layouts through one position owner in crates/acdd-core/src/lint/positions.rs reading the unsafe-libyaml event stream (same parser serde_yaml uses, confined unsafe with RAII cleanup; serde_yaml keeps deserialising; SingleRule keeps fence_line + 1; enclosing-key fallback only when an entry has no own event; docs.rs keeps only Markdown fence discovery), make emitted duplicates.* and docs.* rule ids come from the built-in declarations the catalog lists, and remove the dead routes_to, dispatches, and listens_to edge kinds from entrypoint and dead_tails queries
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
extended_scope:
- path: src/format/lint.rs
  reason: pre-triage 1449 mandatory extension
- path: crates/acdd-index/src/db/analyze/file_domains.rs
  reason: pre-triage 1449 mandatory extension
- path: crates/acdd-index/src/db/traversal/duplicates.rs
  reason: auto:lazy_scope
depends_on:
- details-key-selector
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:rule-sources-and-emitted-ids.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w6
  claim_revision: 1
  contract_revision: 3
  candidate_tree: 039e2c73e5243dd66ba727e240d1a1b758b0c4c9
  committed_oid: 50759b24acde30523d91157115c795938736bf5b
  accepted_at: 2026-12-13T13:59:32.885Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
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
target: Add any-of, not, inside, and has combinators and symbol-scoped selection to ast_pattern rules, and merge the paired repository rules whose path scope, severity, and invariant are identical (the -SHORT/-QUALIFIED/-FS/-STD/-INNER/-EXPECT pairs in .acdd/lint/ and docs acdd-rule blocks, and ARCH-SCOPED-TEMPDIR-SINGLE-OWNER with its -QUALIFIED sibling) into single rules with their examples proven by acdd lint eval, keeping rules with differing path scopes separate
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
depends_on:
- rule-sources-and-emitted-ids
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:ast-pattern-combinators-and-rule-merge.deliver
  gate_id: deliver
  worker_id: grok-deliver-ln005-w7
  claim_revision: 1
  contract_revision: 1
  candidate_tree: 514bfe6f990b1ed83d890571ae97cadede0a459a
  committed_oid: 3f3c6d7690a76b1bb826b8d06b7bfb3ea401a3c6
  accepted_at: 2026-12-13T16:10:54.055Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `7` | **Budget**: `~300` net prod LOC (merging the paired rules shrinks `.acdd/lint/rules.yaml`). Owner decision #1309 Q2 and blackboard #1307 F3: only rules with identical path scope, severity, and invariant merge; `ARCH-TEMPDIR-SINGLE-OWNER` (one exclusion) stays separate from the `ARCH-SCOPED-TEMPDIR-SINGLE-OWNER` pair (nine production-owner exclusions, merged into one rule with one exclusion list, blackboard #1241); the `ARCH-NO-HARDCODED-LANG-*` family stays separate at error until `LS-006`.

### task: builtin-rule-eval-fixtures

```yaml
task_ref: builtin-rule-eval-fixtures
target: Give every built-in lint rule declared in the settings layer exactly one evaluator in one registry of built-in evaluators, so acdd lint eval runs repository-declared multi-file examples for it on the in-memory fixture index with the resolved settings; replace the cognitive-complexity and design-depth rule-id special cases in eval and the built-in evaluator dispatch with that registry, and add eval examples for the rules LS-005 refined (intra_crate_type_homonym, shallow_module)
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
extended_scope:
- path: crates/acdd-index/src/pipeline/shared.rs
  reason: 'Impl review #1538 (2): eval must populate errors and dependencies through the live producers; visibility-only exposure of extract_typed_source_with_digest and prepare_dependencies'
- path: crates/acdd-index/src/db/writer/graph_persistence.rs
  reason: 'Impl review #1538 (2): eval must populate errors and dependencies through the live producers; visibility-only exposure of extract_typed_source_with_digest and prepare_dependencies'
- path: crates/acdd-index/src/db/writer/mod.rs
  reason: 'Impl review #1538 (2): eval must populate errors and dependencies through the live producers; visibility-only exposure of extract_typed_source_with_digest and prepare_dependencies'
- path: crates/acdd-index/src/pipeline/mod.rs
  reason: 'Impl review #1538 (2): eval must populate errors and dependencies through the live producers; visibility-only exposure of extract_typed_source_with_digest and prepare_dependencies'
depends_on:
- ast-pattern-combinators-and-rule-merge
tags:
- default
contract_revision: 1
status: completed
receipt:
  run_id: LN-005-rule-engine-a-20261212175752-3163376-1
  node_cursor: root:builtin-rule-eval-fixtures.deliver
  gate_id: deliver
  worker_id: codex-deliver-ln005-w8
  claim_revision: 1
  contract_revision: 2
  candidate_tree: 3b9c998d0a583302f7c2a41a5b7fe797e459f8fb
  committed_oid: 4db1547c781ccadc958c14800ec0c71e90f4c83e
  accepted_at: 2026-12-13T19:03:31.340Z
  rollup:
    verified_invariants:
      applicable: []
      verified: []
```

- **Wave**: `8` | **Budget**: `~400` net prod LOC (evaluator registry keyed by the built-in declarations, eval dispatch, example validation; +50 for settings-aware embedded fixtures, blackboard #1325).
- **Folded from rule-settings-layer reviews (blackboard #1321 A1, #1324 D5, #1317 (3), #1325)**:
  - *One place applies common settings.* Registry dispatch applies each built-in rule's resolved `enabled`, `severity`, and `invariant` once. Evaluators emit only rule-specific escalation, such as the file-length ratchet error. The post-pass that re-applies settings after evaluation (`apply_builtin_settings`, which compares against the declared default severity) is deleted. Disabled rules are not evaluated at all; today their findings are computed and then dropped. Findings carry their declared default invariant, matching the catalog. This includes `dead_tails` and `duplicates` findings, and the hardcoded invariant in the weakened-assertion evaluator becomes its declared default.
  - *Embedded fixtures follow the settings.* Embedded examples are built from the resolved settings, or are reported explicitly as not applicable to the configured settings. Either way, an accepted option value never turns an embedded example into a false eval failure. Fixtures are built only at the eval seam. Rule loading, the catalog, enforced-invariant lookup, and other metadata consumers build no fixtures. Edge case: accepted boundary values such as cognitive limit `999` with ceiling `1000`, `guarded_types: [Invoice]`, `max_entries` `17`, or `min_external_fns` `9` -> eval still gives meaningful pass/fail results.
  - *Same embedded examples with or without a DB.* Without a DB, `acdd lint eval` runs the same enabled embedded examples that `--list-rules` lists. Only indexed `acdd-rule` block rules need the DB. Owner decision 2026-12-11 (`LS-005` wave 4, blackboard #1231, #1233): `LS-005` proves its refined `intra_crate_type_homonym` and `shallow_module` rules with real-index test matrices because `acdd lint eval` cannot run built-in rules other than cognitive complexity; this task adds that capability and the eval examples for both rules (also #1227, #1230). A fixture path that fails normalization fails validation instead of being scored under its raw spelling (blackboard #1241).
