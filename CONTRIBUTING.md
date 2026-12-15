# Contributing to ContextUnity ACDD

Thank you for your interest in contributing to **ContextUnity ACDD**! We welcome community contributions, bug reports, documentation enhancements, and feature proposals.

> [!NOTE]
> - **Extended Language Scope**: While default languages are stable, the extended language profiles (`--features all-languages` covering Go, Java, C#, Kotlin, PHP, Ruby, C, C++) need further refinement and community contributions to improve language linkers and AST extractions.

---

## Getting Started

### Prerequisites

To build and test ContextUnity ACDD locally, ensure you have:
- **Rust Toolchain**: Stable Rust (edition 2021). Install via [rustup.rs](https://rustup.rs).
- **C Compiler**: `gcc` or `clang` (required for compiling Tree-sitter parsers and bundled SQLite).
- **Git**

### Building the Project

Clone the repository and build the binary:

```bash
git clone https://github.com/ContextUnity/contextunity-acdd.git
cd contextunity-acdd

# Build default profiles (13 languages: Python, Rust, TypeScript, JavaScript, Vue, HTML/Jinja2, SQL, Protobuf, Bash, CSS, JSON, YAML, TOML)
cargo build --locked

# Build with all extended language profiles (Go, Java, C#, Kotlin, PHP, Ruby, C/C++)
cargo build --locked --features all-languages
```

### Build Cache (Recommended)

The workspace is large, so a compiler cache such as [`sccache`](https://github.com/mozilla/sccache) pays off on every rebuild, test run, and pre-commit Clippy pass. Point cargo at a version-independent path, never at a versioned install directory, so upgrading the tool cannot break builds or the pre-commit hook:

```toml
# ~/.cargo/config.toml
[build]
rustc-wrapper = "sccache"   # resolved from PATH; with mise, its shim keeps working across upgrades
```

The same applies to a custom linker such as `mold` in `rustflags`. If the cache ever breaks, bypass it for one command with `RUSTC_WRAPPER= cargo …` and check `sccache --show-stats`.

---

## Quality and Verification Standards

ACDD enforces strict code quality and verification gates on every contribution.

Before submitting a Pull Request, ensure all checks pass:

1. **Format Check**:
   ```bash
   cargo fmt --all -- --check
   bash -o pipefail -c "git ls-files -z -- '*.rs' | xargs -0 rustfmt --edition 2021 --check --"
   ```
   The second command (run under `pipefail` so a failing `git ls-files` fails the check) covers modules that `cargo fmt` never visits (for example those pulled in by build-script-generated `include!` files) and matches the per-file `rustfmt` run of the pre-commit hook.

2. **Strict Clippy (Zero Warnings)**:
   ```bash
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   ```
   The `[workspace.lints.clippy]` table in `Cargo.toml` applies to every crate and target (each member declares `[lints] workspace = true`). Besides `dbg_macro`, `todo`, and `unimplemented`, it denies `allow_attributes`, `allow_attributes_without_reason`, `cast_possible_truncation`, `cast_possible_wrap`, `cast_sign_loss`, `fn_params_excessive_bools`, `let_underscore_must_use`, `struct_excessive_bools`, `unnecessary_wraps`, `unused_self`, and `wildcard_imports`. Fix what these lints report:
   - Convert numbers with `TryFrom` (propagate the error, or saturate when the bound is a documented invariant); use `cast_signed()` / `cast_unsigned()` only for intentional bit reinterpretation such as hashes.
   - Propagate or handle `#[must_use]` results instead of discarding them with `let _ =`.
   - Replace related or mutually exclusive `bool` fields and parameters with an enum or an options struct, import items by name, and drop an unused `self` or an always-`Ok`/`Some` wrapper from the signature.

   Never write `#[allow(...)]`. When a finding is genuinely intended, put `#[expect(<lint>, reason = "<why>")]` on the narrowest item or statement, for example a best-effort cleanup whose outcome is already decided, a `Drop` impl, or independent CLI/MCP flags whose wire shape a struct would change. Remove unused parameters and values from signatures rather than silencing them with `let _ = x;` or a `_` prefix; only trait implementations, callbacks whose signature an external API fixes, and `cfg`-gated platform or feature stubs keep them. Pure style lints (`too_many_lines`, `map_unwrap_or`, `redundant_closure_for_method_calls`) stay off.

3. **Workspace Test Suite & Validation**:
   ```bash
   cargo test --test commitment_integrity
   cargo test --workspace --lib
   cargo test --workspace --all-targets
   cargo run -- docs check
   cargo run -- validate
   ```

4. **Required Gates**:
   Refer to [TESTS.md](TESTS.md) for domain-specific test counts, milestone handoff gates, and verification rules.

---

## Contribution Workflow

### 1. Issues & Discussions
- If you find a bug, open an issue detailing steps to reproduce, client environment (e.g. VS Code, Cursor, Claude Desktop), and relevant error logs.
- For architectural proposals or adding new language profiles, start a discussion or draft an issue first.

### 2. Creating a Branch
- Branch from `main` with a descriptive name (`fix/issue-description` or `feat/feature-name`).
- For milestone work managed via ACDD, follow the worktree guidelines in [AGENTS.md](AGENTS.md).

### 3. Writing Tests First (Seam & Regression Tests)
- Every bug fix should include a failing regression test proving the defect before the fix.
- New capabilities should include production-seam tests exercising observable behavior rather than internal mock-only details.

### 4. Documentation Co-Evolution
- If your change affects public CLI commands, MCP tool contracts, configuration schemas, or workflows:
  - Update corresponding documentation under `docs/reference/`.
  - Preserve documentation formatting rules specified in [docs/AGENTS.md](docs/AGENTS.md) (frontmatter, backticked code symbols, invariant alerts).

### 5. Submitting a Pull Request
- Provide a clear, concise PR description summarizing the changes and referencing any related issues.
- Verify that CI passes all format, clippy, and test gates.

---

## Community Guidelines

- Be respectful, constructive, and collaborative in discussions, code reviews, and issue threads.
- Adhere to open-source best practices.

---

## License

By contributing to ContextUnity ACDD, you agree that your contributions will be licensed under the [MIT License](LICENSE).
