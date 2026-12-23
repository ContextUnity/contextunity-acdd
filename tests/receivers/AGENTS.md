# Value Flow Receivers Test Suite

Subtree tests for receiver inference, type propagation, and method dispatch.

## Routing and Architecture

Subdirectories group the tests by language backend:

- `rust/`: Rust field chains, trait dispatch, pointer receivers, builtin receivers, value-flow cases, and cross-file module paths.
- `python/`: Python bindings, branch joins, factories, collections, member resolution, and inheritance cases.

## Non-Negotiable Invariants

- Put public value-flow integration cases here. Keep private reducer unit tests beside source code.
- Every receiver claim must test exact resolution separately from possible targets.
- Exercise complete joins, incomplete joins, and unknown alternatives. Possible targets must never appear as exact `calls` edges.
- Split test files strictly by logical domain and contract boundaries, not solely for line count.

`tests/linker/receivers/` wires the tests in `tests/receivers/{rust,python}`
inside the existing `linker` Cargo target. Focused commands such as
`rust::field_chains::` and `python::branch_joins::` filter backend modules directly.

## Verification Commands

Run language-specific receiver suites:
```bash
cargo test --test linker rust::
cargo test --test linker python::
```
