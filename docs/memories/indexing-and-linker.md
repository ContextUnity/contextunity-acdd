---
id: MEM-005
title: Indexing, Linker Precision, Search, and Lint Engine Memory
spec: memories
status: active
owners:
  - crates/acdd-index/src/**
  - src/engine/**
  - .acdd/lint/**
---

# Indexing, Linker Precision, Search, and Lint Engine

### rule: typed-graph-enums-over-raw-details
```yaml
scope:
  - crates/acdd-index/src/**
  - crates/acdd-lint/src/**
symbols:
  - NodeSemanticEntry
statement: Store AST/linker facts in Copy enums (NodeKind, EdgeKind, EdgeConfidence, LanguageId) and NodeSemanticEntry via struct_codecs! instead of raw node.details[...] lookups or JSON maps (ARCH-L2-NO-RAW-NODE-DETAILS-INDEX).
status: active
evidence:
  - AR-005-typed-graph-core-linker-traits-and-idiomatic-cleanup
```

### rule: agnostic-linker-sql-keys-and-fallback-discipline
```yaml
scope:
  - crates/acdd-index/src/linker/**
  - crates/acdd-index/src/languages/**
  - crates/acdd-index/src/db/lint/**
  - src/state_bridge/code_domain/signature_scope.rs
symbols:
  - LanguageLinker
  - identifier_keys
  - resolve_imported_member
  - ValuePositionSyntax
statement: Keep language hooks behind LanguageLinker (no language literals in universal linker/lint), canonicalize SQL keys via identifier_keys, drop single-element fallbacks in resolve_imported_member, and extract value-position callables declaratively through ValuePositionSyntax.
status: active
evidence:
  - AR-005-typed-graph-core-linker-traits-and-idiomatic-cleanup
  - UX-003-knapsack-context-rrf-search-and-sql-callers
  - LS-004-rust-entrypoints-and-inline-module-exports
  - LS-016-value-position-references-and-unified-liveness
```

### rule: rrf-paging-pulse-isolation-selectors-and-fts-rowid
```yaml
scope:
  - crates/acdd-index/src/db/symbols/**
  - crates/acdd-index/src/db/reader/**
  - crates/acdd-index/src/db/writer/**
  - crates/acdd-index/src/db/commitments/**
symbols:
  - search_graph_pulse
statement: 'Skip edges queries when include_pulse=false or exact mode is set, stabilize 500-hit RRF shortlist cutoffs, keep FTS5 rowids signed i64 (never hashing u64), and enforce ., ::, and #private selector boundaries.'
status: active
evidence:
  - UX-003-knapsack-context-rrf-search-and-sql-callers
  - PF-004-fts-fastpath-codec-safety-and-pipeline-cleanup
```

### rule: value-flow-scope-unfiltered-lint-and-hunk-snapshots
```yaml
scope:
  - crates/acdd-index/src/linker/resolution/value_flow_phase/**
  - crates/acdd-index/src/db/lint/**
  - crates/acdd-index/src/db/traversal/**
symbols:
  - collect_changed_symbol_seeds
  - run_lint_with_diff
statement: Preserve module lexical scope across value_flow_phase splits (--test linker + import_provenance), evaluate doc_integrity on unfiltered loaded_rules before --rule filtering, and return empty seeds on snapshot overflow without scanning sibling tracked files.
status: active
evidence:
  - AR-002-modularize-db-reader-and-traversal
  - AR-003-unified-lint-engine-and-documentation-profile
  - docs/adr/0015-retrospective-memory-and-diff-aware-context.md
```

### rule: lint-rule-test-externals-and-fixture-proofs
```yaml
scope:
  - .acdd/lint/**
  - crates/acdd-index/src/db/lint/**
  - tests/acdd/**
symbols:
  - run_lint_with_diff
statement: 'single_owner misses #[cfg(test)] external imports because test externals are unindexed; use ast_pattern with explicit to.zones and prove every lint rule fires via a positive/negative seam test.'
status: active
evidence:
  - LN-001-canonical-owner-lint-rules
  - AR-007-host-sqlite-engine-isolation-and-workspace-facade
  - .acdd/lint/rules.yaml
```

### rule: codemap-facade-errors-and-docs-link-normalization
```yaml
scope:
  - crates/acdd-index/src/db/facade/codemap.rs
  - crates/acdd-index/src/db/facade/codemap_handle.rs
  - crates/acdd-index/src/docs/links.rs
  - crates/acdd-core/src/fs.rs
symbols:
  - CodeMapReader
  - IndexError
  - SelectorError
  - resolve_link_target
statement: 'Keep raw SQLite/Tree-sitter/Markdown parsers out of host src/** behind CodeMapReader, preserve typed SelectorError envelopes across IndexError, and normalize .. segments before read_confined_utf8.'
status: active
evidence:
  - AR-007-host-sqlite-engine-isolation-and-workspace-facade
  - crates/acdd-index/src/db/facade/codemap.rs
  - crates/acdd-index/src/docs/links.rs
```

### rule: upstream-language-facts-and-per-tree-value-flow
```yaml
scope:
  - crates/acdd-index/src/db/lint/**
  - crates/acdd-index/src/languages/**
  - crates/acdd-index/src/ast/**
statement: Never lex language syntax in generic db/lint rules (emit facts upstream from language extractors) and keep value-flow scopes in per-tree frames rather than thread_local globals.
status: active
evidence:
  - RETRO-005 (LS-005)
```

### rule: single-lint-settings-owner-and-parser-reuse
```yaml
scope:
  - crates/acdd-lint/src/**
  - crates/acdd-index/src/db/lint/**
statement: Decode .acdd/lint and acdd-rule settings/provenance through one owner so lint, eval, edit_pulse, and catalog stay aligned; reuse locked parsers instead of hand-written YAML lexers.
status: active
evidence:
  - RETRO-008 (LN-005)
```

### rule: module-split-rule-selector-and-feature-checks
```yaml
scope:
  - crates/acdd-index/src/**
  - .acdd/lint/**
  - docs/**
statement: When splitting or moving modules, sweep acdd-rule blocks, ADR/doc links, and .acdd/lint selectors, check wide_directory/shallow_module, and verify cargo check -p acdd-index --no-default-features.
status: active
evidence:
  - RETRO-010 (AR-009)
  - RETRO-011 (LS-007)
```
