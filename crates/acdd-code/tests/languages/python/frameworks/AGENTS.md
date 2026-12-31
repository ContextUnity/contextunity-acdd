# Python Framework Receiver Tests

`frameworks.rs` loads the Python framework contract groups:

- `import_provenance.rs`: external imports, aliases, and local framework members.
- `routing.rs`: route decorators and mapping calls.
- `manifest_packs.rs`: Starlette and FastAPI manifest relations.
- `gridviewspec.rs`: GridViewSpec manifest bindings.

`django.rs` owns persisted Django/DRF member providers, finite return status,
receiver authority and class identity, and unique ViewSet router handlers.

`lineage.rs` owns imported framework providers, local protocol targets, unproved
receiver negatives, and linked-project identity isolation. Keep its source workspaces
physical. The production writer builds each workspace independently.

The production writer builds the read-only Django fixture once. Every
test receives an independent SQLite backup.

- Keep assertions in domain tests.
- Keep framework mutation and fresh cold comparisons on their physical workspaces.

Run `cargo test --test languages languages::python::frameworks::` and
`cargo clippy --test languages --all-features -- -D warnings`.
