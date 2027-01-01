---
doc_type: api
title: acdd-code CLI reference
---

# `acdd-code` CLI reference

`acdd-code` is the standalone code-indexing, AST-extraction, cross-file linking, and unified linting binary built from `crates/acdd-code`.

## Two-binary boundary

- Slim `acdd` compiles with zero `tree-sitter*` dependencies and delegates code-map, search, lint, AST, and live-edit operations to the sibling `acdd-code` binary through the typed NDJSON `CodeProviderClient` contract (`ENGINE_SCHEMA_VERSION = 23`).
- Place `acdd-code` alongside `acdd` in the same binary directory (for example `target/release/{acdd,acdd-code}` or `~/.local/bin/{acdd,acdd-code}`). Missing or schema-skewed companion binaries fail closed.
- Compile-time language profiles (`lang-*`, `all-languages`) live on `acdd-code`. Lint contracts and evaluators are always compiled into `acdd-code` (there is no `feature = "lint"` toggle).

## Global options

```sh
acdd-code [-C|--root <DIR>] [--db <PATH>] <COMMAND>
```

| Option | Default | Purpose |
| --- | --- | --- |
| `-C`, `--root <DIR>` | `.` | Workspace root directory. |
| `--db <PATH>` | `<root>/.acdd/code-map.sqlite` | Override the SQLite code-map path. |

## Commands

| Command | Arguments | Purpose |
| --- | --- | --- |
| `build` | `[-o\|--output <PATH>] [--full]` | Build or refresh `.acdd/code-map.sqlite` (short-circuiting unchanged workspaces unless `--full` is set) and emit `.acdd/codemap-metrics.json`. |
| `overview` | `[--path <PATH>]` | Emit workspace or scoped overview payload (`parse_errors` and `parse_gaps` split). |
| `analyze` | `<MODE> [TARGET] [--to <TO>]` | Run a bounded graph analysis mode (`summary`, `hotspots`, `boundary`, `path`, `entrypoints`, `diff_impact`, `cochange`, `file_domains`, `score`). |
| `lint` | `[--categories <CAT>]... [--path <PATH>] [--live-edit <PATH>]` | Run unified architectural, documentation, syntax (`syntax.parse` / `syntax.parse_gap`), duplicate, dead-tail, and cycle checks; repeat `--categories <CAT>` for multiple categories (`--live-edit` runs the single-file edit pulse and cannot combine with `--categories`). |
| `query export` | `[--format json\|graphml] [--scope <SCOPE>] [--seed <SEED>] [--max-depth <N>]` | Export the deterministic Spectrum Architecture Map (`max-depth` defaults to `4`). |
| `stdio-oneshot` | — | Read one typed NDJSON `CodeRequest` from stdin and write one `CodeResponse` to stdout. |
| `stdio-serve` | — | Serve sequential typed NDJSON `CodeRequest` frames over stdio until EOF. |
| `hook-probe` | — | Fast-path single NDJSON `HookProbe` request/response over stdio for live-edit hooks. |

## Building language cells

```sh
cargo build -p acdd-code --release --locked
cargo build -p acdd-code --release --locked --features all-languages
cargo build -p acdd-code --release --locked --no-default-features --features lang-rust
```

See [CLI reference](cli.md) for host `acdd` commands and [Language support](languages.md) for compiled profiles and `GrammarFidelity`.
