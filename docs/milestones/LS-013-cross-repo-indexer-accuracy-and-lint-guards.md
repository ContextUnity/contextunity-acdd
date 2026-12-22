---
id: LS-013-cross-repo-indexer-accuracy-and-lint-guards
title: "Cross-repo config decoupling, file roles, manifest discovery, and structural lint precision"
spec: contract
status: planned
depends_on:
  - LS-012-generated-language-vocabularies-and-python-resolution
guidance:
  hitl: pro
owners:
  - crates/acdd-core/src/
  - crates/acdd-lint/src/
  - crates/acdd-state/src/machine/
  - crates/acdd-state/src/validate.rs
  - crates/acdd-index/src/ast/visitor/integrity_facts.rs
  - crates/acdd-index/src/db/
  - crates/acdd-index/src/languages/
  - crates/acdd-index/src/linker/
  - crates/acdd-index/src/pipeline/
  - crates/acdd-index/src/scanner/
  - src/cli/
  - src/mcp/
  - src/state_bridge/services.rs
  - .acdd/lint/
  - tests/acdd/
  - tests/core/
  - tests/framework_manifests/
  - tests/languages/
  - tests/query_context/
  - docs/architecture/
  - docs/reference/
  - docs/milestones/LS-013-cross-repo-indexer-accuracy-and-lint-guards.md
  - ROADMAP.md
  - CHANGELOG.md
invariants:
  - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit `--config`/`--adapter` overrides thread into `check_configured_state_db_collision`, pure `acdd-index` commands are decoupled from state-engine `specs:` workflow schema drift (with rename hints for `profile -> workflow`), `acdd validate` checks nonexistent `scope` paths and `scope` outside `owners`, `--severity warning` aliases `warn`, and explicit `--rule <cat>.*` auto-enables its owning lint category.'
  - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated` and `nodes.generated` derive exclusively from `FileRoleClassifier` (`INV-FILE-ROLE-SINGLE-OWNER`), `test_*` prefix classification outside test directories is language-conventional (so Rust `test_*.rs` production modules are never masked as `is_test = 1`), `conftest.py` classifies as `Test`, and companion declaration files (`.pyi`, `.d.ts`) merge into their sibling runtime module symbol table via `LanguageProfile` (feature-gated profiles such as C/Ruby/Go stay opt-in).'
  - 'INV-MANIFEST-COORDINATE-EXACT: `DependencyRegistry` preserves raw `@scope/pkg` coordinates, resolves PyPI distribution-to-import aliases and lockfile transitive workspace dependencies independently of source `exclude` rules, includes linked-workspace roots even when `include_linked_lint: false`, discovers root PEP 621 manifests and `executionEnvironments[].extraPaths`, surfaces out-of-root subproject discovery diagnostics, and removes unsafe workspace-global name exemptions.'
  - 'INV-SHARED-CODE-LANGUAGE-FREE: All visibility-tier (`VisibilityModel`), homonym, pass-through, duplicate-entropy, framework-magic reference, and reachability behaviors derive from `LanguageProfile` capabilities and framework manifests rather than hardcoded language branches.'
acceptance_criteria:
  - 'AC-1: Explicit `--config`/`--adapter` overrides apply to `check_configured_state_db_collision`; pure `acdd build`/`query`/`lint` succeed when unrelated `specs:` keys drift while state commands emit targeted rename hints (`profile` to `workflow`); `acdd validate` warns on nonexistent `scope` paths and `scope` outside `owners`; `acdd lint --severity warning` aliases `warn`; and CLI/MCP auto-enable owning categories for `--rule <cat>.*`.'
  - 'AC-2: `test_*` prefix outside test directories is language-conventional in `crates/acdd-core/src/file_roles.rs` (unmasking Rust `test_discovery.rs`, `test_scope.rs`, `test_strength.rs`, `test_strength_examples.rs`, removing `"**/test_*.rs"` from `rules.yaml`, and splitting the 3 exposed `CC > 20` functions: `39`, `31`, `25`), `conftest.py` classifies as `FileRole::Test`, `files.generated`/`nodes.generated` sync from `FileRoleClassifier` using extraction evidence (no FS I/O in `acdd-core`) excluding generated/ambient-stub files from health denominators and hygiene lints, and compiled companion stubs (`.pyi`, `.d.ts`) merge into sibling runtime module symbol tables without duplicate qualnames.'
  - 'AC-3: `DependencyRegistry` resolves PyPI distribution-to-import aliases (`python-dotenv->dotenv`, `psycopg2-binary->psycopg2`, `PyYAML->yaml`, `grpcio->grpc`, `protobuf->google.protobuf`, `beautifulsoup4->bs4`, `python-telegram-bot->telegram`, `python-jose->jose`, `argon2-cffi->argon2`, `ag-ui-protocol->ag_ui`, `psycopg[pool]->psycopg_pool`, `django-treebeard->treebeard`), workspace/root-dev transitive deps via lockfiles (`uv.lock`, `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, and feature-gated `go.sum`) independently of source `exclude` rules, preserves `@scope/pkg`, includes linked-workspace roots even with `include_linked_lint: false`, replaces unsafe workspace-global name exemptions with scoped provenance, discovers root PEP 621 manifests and `executionEnvironments[].extraPaths`, emits out-of-root subproject diagnostics, and stitches cross-workspace `{% load ... %}`.'
  - 'AC-4: `LanguageProfile` declares `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) with separate visibility and export-reachability capabilities; `framework_magic` emits `EdgeKind::References` on workspace `ReceiverType` (`CliConfig.model_validate`) and locally imported argument objects (`CliRunner().invoke(app)`); `dead_tails` reports only outer dead roots (eliminating nested-function inflation) and credits them in `phantom_tested`; and bare decorators, external-base overrides, bodyless overload/Protocol defs, alias/subscript/return-closure references, declarative admin/ORM/URL callbacks, and `importlib.util.spec_from_file_location` harnesses are recognized.'
  - 'AC-5: `intra_crate_type_homonym` keys nested inner types as `Parent.Inner` (excluding `Model.Meta`/`Config` false positives inside the same package); `duplicates.block` performs cross-bucket subsumption (`>= 80%` overlap); `field_leak` exempts ORM/data-carrier models (`models.Model`/`@dataclass`/`BaseModel`); `test_only_param` exempts public library optional-default kwargs; `test_strength` recognizes `sleep(0)` yield and `assert_outcomes`/`fail`; `reuse_hint` guards sync/async parity and wording; and `pass_through`/`signature_homonym` respect protocol/lifecycle overrides, `anonymous@` closures, standalone CLI `main`, and low-entropy guard loops.'
required_skills:
  - acdd
  - contract-planning
  - test-suite-rules
repositories: []
linked_to: []
---

# LS-013: Cross-repo config decoupling, file roles, manifest discovery, and structural lint precision

Reshaped into **5 cohesive tasks across 2 waves** after the 3-auditor 6-repository synthesis (`neon-high-master-architecture-plan.md`):
- Old `AC-10` moved to **`LN-008`** (`violation-caller-allow-policy-dominance-and-score`).
- Old `AC-4..AC-8` (value-flow, `resolution_coverage.span` seam, and web/CSS/template linking) extracted to **`LS-015`**.
- Uncompiled feature-gated profiles (C/Ruby/Go `.h`, `.rbi`, `go.sum`) are explicitly treated as feature-gated rather than unconditional requirements.

## Tasks in this milestone

### task: config-decoupling-validation-and-cli-ergonomics

```yaml
task_ref: config-decoupling-validation-and-cli-ergonomics
target: "Thread explicit `--config`/`--adapter` through `check_configured_state_db_collision`, decouple pure `acdd-index` commands from `specs:` workflow schema drift with `profile -> workflow` hints, validate nonexistent `scope` paths and `scope` outside `owners` in `acdd validate`, alias `--severity warning` to `warn`, and auto-enable owning categories for `--rule <cat>.*`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/config/
  - crates/acdd-state/src/machine/scope.rs
  - crates/acdd-index/src/pipeline/cold.rs
  - crates/acdd-lint/src/closed_enums.rs
  - src/cli/
  - src/mcp/
  - src/state_bridge/services.rs
  - tests/acdd/
  - docs/reference/cli.md
invariants:
  - 'INV-CONFIG-OVERRIDE-RESPECTED: Explicit overrides apply consistently and pure index commands never fail closed on unrelated state-engine `specs:` workflow schema drift.'
acceptance_criteria:
  - 'AC-1: `--config`/`--adapter` forwards into `check_configured_state_db_collision`; pure index/lint commands ignore unrelated `specs:` drift while state commands emit `profile -> workflow` rename hints; `acdd validate` warns on nonexistent `scope` paths and `scope` outside `owners`; `--severity warning` aliases `warn`; and CLI/MCP `--rule <cat>.*` auto-enables non-default categories (`cycles`, `duplicates`, `dead_tails`).'
status: planned
subtasks:
  - subtask_ref: thread-adapter-and-decouple-specs-schema
    title: "Forward explicit adapter_path into check_configured_state_db_collision, decouple index config loading from specs: workflow schema validation, and add profile->workflow rename hints"
  - subtask_ref: validate-scope-warnings-and-rule-category-auto-enable
    title: "Warn on nonexistent/out-of-owner task scope paths in acdd validate, alias --severity warning to warn, and auto-enable owning categories for --rule <cat>.*"
```

### task: file-roles-generated-stubs-and-rust-test-prefix

```yaml
task_ref: file-roles-generated-stubs-and-rust-test-prefix
target: "Make `test_*` prefix outside test directories language-conventional (fixing 4 Rust prod files masked as `is_test = 1` and splitting their 3 exposed `CC > 20` functions), classify `conftest.py` as `Test`, sync `files.generated`/`nodes.generated` from `FileRoleClassifier` using extraction evidence, and merge compiled companion stubs (`.pyi`, `.d.ts`) into sibling runtime modules"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-core/src/file_roles.rs
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/pipeline/cold_extraction.rs
  - crates/acdd-index/src/pipeline/delta_frontiers.rs
  - crates/acdd-index/src/db/writer/ingest.rs
  - crates/acdd-index/src/db/reader/
  - crates/acdd-index/src/db/symbols/test_discovery.rs
  - crates/acdd-index/src/db/lint/hygiene/test_strength.rs
  - crates/acdd-index/src/db/lint/types/
  - crates/acdd-index/src/db/traversal/dead_tails/
  - crates/acdd-index/src/db/traversal/duplicates/
  - crates/acdd-index/src/linker/indexing.rs
  - .acdd/lint/rules.yaml
  - tests/core/
  - docs/architecture/indexing.md
invariants:
  - 'INV-FILE-ROLE-GENERATED-SYNC: `files.generated`, `nodes.generated`, and `test_*` role classification derive solely from `FileRoleClassifier` without FS I/O in `acdd-core`.'
acceptance_criteria:
  - 'AC-2: Rust production modules `test_discovery.rs`, `test_scope.rs`, `test_strength.rs`, and `test_strength_examples.rs` index as `is_test = 0`, `"**/test_*.rs"` is removed from `rules.yaml`, and the 3 exposed `CC > 20` functions (`tests_paged_with_path`, `call_paths`, `collect_test_strength_violations`) are split below ceiling 20; `conftest.py` classifies as `Test`; generated files (`_pb2*.py*`, `.g.ts`, `@generated`/`DO NOT EDIT` headers via extraction evidence) persist `generated = 1` and are excluded from health denominators and hygiene lints; and compiled `.pyi`/`.d.ts` companion stubs merge into sibling runtime modules.'
status: planned
subtasks:
  - subtask_ref: rust-test-prefix-role-and-cc-splits
    title: "Make test_* outside test dirs language-conventional in file_roles.rs, classify conftest.py as Test, remove '**/test_*.rs' mask, and split the 3 exposed CC > 20 functions"
  - subtask_ref: sync-generated-role-and-companion-stubs
    title: "Sync files.generated/nodes.generated from FileRoleClassifier via extraction evidence and merge compiled .pyi/.d.ts companion stubs"
```

### task: lockfile-coords-manifests-and-cross-workspace-discovery

```yaml
task_ref: lockfile-coords-manifests-and-cross-workspace-discovery
target: "Resolve PyPI distribution-to-import aliases and lockfile transitive workspace deps independently of source `exclude`, preserve `@scope/pkg`, include linked-workspace roots even when `include_linked_lint: false`, replace unsafe workspace-global name exemptions with scoped provenance, discover root PEP 621 manifests and `executionEnvironments[].extraPaths`, report out-of-root subprojects, and stitch cross-workspace `{% load ... %}`"
contract_revision: 1
depends_on: []
tags:
  - default
scope:
  - crates/acdd-index/src/languages/dependency_registry/
  - crates/acdd-index/src/db/lint/hygiene/unresolved_imports.rs
  - crates/acdd-index/src/scanner/discovery.rs
  - crates/acdd-index/src/linker/html/templates.rs
  - tests/framework_manifests/
  - docs/reference/acdd.md
invariants:
  - 'INV-MANIFEST-COORDINATE-EXACT: Raw package coordinates, lockfile dependency graphs, linked-workspace roots, and scoped import provenance remain exact without workspace-global name exemptions.'
acceptance_criteria:
  - 'AC-3: Distribution-to-import mismatches (`python-dotenv->dotenv`, `psycopg2-binary->psycopg2`, `PyYAML->yaml`, `grpcio->grpc`, `protobuf->google.protobuf`, `beautifulsoup4->bs4`, `python-telegram-bot->telegram`, `python-jose->jose`, `argon2-cffi->argon2`, `ag-ui-protocol->ag_ui`, `psycopg[pool]->psycopg_pool`, `django-treebeard->treebeard`), lockfiles (`uv.lock`, `Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, feature-gated `go.sum`) read independently of source `exclude`, `@scope/pkg`, linked-workspace roots with `include_linked_lint: false`, scoped provenance (no workspace-global exemption), root PEP 621 manifests, `executionEnvironments[].extraPaths`, out-of-root subproject diagnostics, and cross-workspace `{% load ... %}` all pass contract matrices.'
status: planned
subtasks:
  - subtask_ref: lockfile-pypi-aliases-and-scoped-provenance
    title: "Add PyPI distribution-to-import aliases, parse lockfiles independently of source exclude, preserve @scope/pkg, include linked-workspace roots, and remove workspace-global name exemptions"
  - subtask_ref: root-manifests-exec-envs-and-linked-exports
    title: "Discover root PEP 621 manifests and out-of-root subproject diagnostics, support executionEnvironments[].extraPaths, and stitch cross-workspace template exports"
```

### task: visibility-model-and-framework-reachability

```yaml
task_ref: visibility-model-and-framework-reachability
target: "Declare `VisibilityModel` (`PackageScoped` vs `FileAndBarrel`) with separate visibility and export-reachability capabilities, emit `EdgeKind::References` on workspace `ReceiverType` for `framework_magic` and locally imported argument objects, report only outer dead roots in `dead_tails` (credited in `phantom_tested`), and recognize declarative callbacks, bare decorators, external-base overrides, bodyless overload/Protocol defs, and dynamic-import test harnesses"
contract_revision: 2
depends_on:
  - file-roles-generated-stubs-and-rust-test-prefix
tags:
  - default
scope:
  - crates/acdd-index/src/languages/profile/
  - crates/acdd-index/src/languages/manifests/
  - crates/acdd-index/src/linker/rust/
  - crates/acdd-index/src/linker/framework/
  - crates/acdd-index/src/linker/facts/
  - crates/acdd-index/src/linker/value_flow/
  - crates/acdd-index/src/linker/semantic_context/
  - crates/acdd-index/src/linker/resolution/mod.rs
  - crates/acdd-index/src/db/lint/hygiene/dead_tails.rs
  - crates/acdd-index/src/db/lint/hygiene/production_paths.rs
  - crates/acdd-index/src/db/lint/hygiene/unused_public_api/
  - crates/acdd-index/src/db/lint/design_depth/over_wide.rs
  - crates/acdd-index/src/db/traversal/dead_tails/
  - tests/languages/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Visibility tiers, framework-magic reference edges, and dead-tail entrypoint recognition come from `LanguageProfile` and manifests.'
acceptance_criteria:
  - 'AC-4: `over_wide_visibility` checks only single-file-only symbols or unused barrel exports in `FileAndBarrel` languages without counting dead internal imports as live consumers; `framework_magic` emits `EdgeKind::References` for `CliConfig.model_validate` and `CliRunner().invoke(app)`; `dead_tails` reports only outer dead roots (stopping nested-function inflation) and names them in `phantom_tested`; bare decorators, external-base overrides, bodyless overload/Protocol defs, alias/subscript/return-closure references, declarative admin/ORM/URL callbacks, and `importlib.util.spec_from_file_location` harnesses are credited; and valid Rust scoped imports (e.g. `use LintCategory::{..}` unmasked by #2955 / #2958) resolve in `linker/rust/` with zero regression on `contextunity-acdd` (`arch.unresolved_import` back at <= 10).'
status: planned
subtasks:
  - subtask_ref: profile-visibility-model-and-framework-refs
    title: "Declare VisibilityModel on LanguageProfile, tighten over_wide_visibility, and emit References edges for framework_magic and argument objects"
  - subtask_ref: outer-dead-roots-and-declarative-entrypoints
    title: "Emit only outer dead roots in dead_tails/phantom_tested and credit bare decorators, external-base overrides, bodyless defs, and dynamic-import harnesses"
```

### task: structural-lint-guards-homonyms-and-block-duplicates

```yaml
task_ref: structural-lint-guards-homonyms-and-block-duplicates
target: "Fix nested-type `intra_crate_type_homonym` (`Parent.Inner` for `class Meta`/`Config`), add cross-bucket subsumption (`>= 80%` overlap) to `duplicates.block`, add capability/entropy guards for `field_leak`, `test_only_param`, `pass_through`, and `signature_homonym`, recognize `sleep(0)`/`assert_outcomes`/`fail` in `test_strength`, and add sync/async parity + wording fix in `reuse_hint`"
contract_revision: 1
depends_on:
  - file-roles-generated-stubs-and-rust-test-prefix
tags:
  - default
scope:
  - crates/acdd-index/src/db/lint/syntax/
  - crates/acdd-index/src/db/lint/design_depth/
  - crates/acdd-index/src/db/lint/duplicates.rs
  - crates/acdd-index/src/db/traversal/duplicates/similarity.rs
  - crates/acdd-index/src/db/lint/hygiene/test_strength.rs
  - crates/acdd-index/src/db/lint/hygiene/error_hygiene.rs
  - tests/languages/
  - tests/query_context/
invariants:
  - 'INV-SHARED-CODE-LANGUAGE-FREE: Structural lint guards use profile capabilities, nesting keys, and entropy thresholds rather than hardcoded language branches.'
acceptance_criteria:
  - 'AC-5: Nested inner types (`Model.Meta`, `Config`) key as `Parent.Inner` in `intra_crate_type_homonym`; `duplicates.block` subsumes overlapping sub-windows (`>= 80%` overlap across all members); `field_leak` exempts ORM/data-carrier models (`models.Model`/`@dataclass`/`BaseModel`); `test_only_param` exempts public library optional-default kwargs; `pass_through`/`signature_homonym` skip protocol/lifecycle overrides, `anonymous@` closures, standalone CLI `main`, and low-entropy 5–7 line guard loops; `test_strength` accepts `sleep(0)` yield and `assert_outcomes`/`fail`; and `reuse_hint` guards sync/async parity with corrected wording.'
status: planned
subtasks:
  - subtask_ref: homonym-nested-keys-and-block-subsumption
    title: "Key nested inner types as Parent.Inner in intra_crate_type_homonym and add cross-bucket subsumption to duplicates.block"
  - subtask_ref: capability-entropy-test-strength-and-reuse-hint-guards
    title: "Add ORM/data-carrier, optional-kwarg, lifecycle/entropy guards, sleep(0)/assert_outcomes in test_strength, and sync/async guard in reuse_hint"
```
