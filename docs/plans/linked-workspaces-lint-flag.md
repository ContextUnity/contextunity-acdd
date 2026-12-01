---
id: linked-workspaces-lint-flag
title: "Opt-In Linting for Linked Workspaces (`linked_workspaces[].lint`)"
doc_type: plan
status: planned
---

# Opt-In Linting for Linked Workspaces (`linked_workspaces[].lint`)

## Goal

Add an optional boolean `lint` field (default `false`) to each `linked_workspaces` entry in `acdd.yaml`:

- When `lint` is `false` (default), linked workspaces remain indexed for `get_doc`, `search_docs`, `code_map_*`, and `acdd-rule` discovery, but `acdd lint` does **not** emit lint violations originating in files belonging to that linked workspace (`[<name>]/...`).
- When `lint: true`, diagnostics from files in that linked workspace are emitted as before.

## Scope

- `crates/acdd-core/src/config/schema.rs`: add `lint: Option<bool>` on `LinkedWorkspaceConfig` and `#[serde(default)] pub lint: bool` on `LinkedWorkspace`.
- `crates/acdd-core/src/config/linked.rs`: propagate `lint: lw_cfg.lint.unwrap_or(false)` when resolving `LinkedWorkspace`.
- `crates/acdd-index/src/db/lint/types.rs` & `crates/acdd-index/src/db/lint/mod.rs`: load `MetadataKey::AdapterLinkedWorkspaces` in `LintScope`, exclude paths belonging to linked workspaces with `lint == false` from `LintScope::in_scope` and final violation retention.
- `crates/acdd-state/src/validate.rs` & test fixtures constructing `LinkedWorkspace`: initialize `lint: false`.
- Unit and integration tests covering `lint: false` (default) and `lint: true` in `acdd-core` and `acdd-index` / `tests/`.

## Acceptance

1. `acdd.yaml` accepts `linked_workspaces[].lint: true | false` and defaults to `false` when omitted.
2. `acdd lint` suppresses diagnostics originating in linked workspace files when `lint: false` (default) while preserving indexing (`get_doc`, `search_docs`, `code_map_*`, `acdd-rule` discovery).
3. `acdd lint` emits diagnostics from linked workspace files when `lint: true`.
4. `cargo test` passes and `acdd -C /home/oleksii/ContextUnity/contextunity-ext-kb lint` passes with 0 errors.
