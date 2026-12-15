---
title: "Lint Rule Recipes & Anti-Pattern Guards"
doc_type: guide
---

# Lint Rule Recipes & Anti-Pattern Guards

ACDD enforces repository-specific invariants and anti-pattern guards declaratively through `.acdd/lint/*.yaml` files and Markdown `acdd-rule` blocks. Prefer small, scoped declarative rules over broad built-in heuristics: a 10-line rule with explicit `zones` and `examples` stays noise-free across languages and adapts cleanly to each repository's architecture.

## Choosing the right primitive

| Goal | Primitive | Why |
| --- | --- | --- |
| Restrict a low-level API, subprocess, or DB driver to one module | `single_owner` or `ast_pattern` | Graph-exact (`single_owner`) or syntax-exact (`ast_pattern`) with zero false positives |
| Block a layer from importing another layer | `allow_only_dependencies` or `forbid_dependency` | Uses indexed module dependencies, not string matching |
| Stop error-message substring branching, debug prints, or ad-hoc classifiers | `ast_pattern` (`any_of` / `not` / `inside` / `has`) | Matches exact AST shapes in scoped production zones |
| Require providers/handlers to implement a trait or base class | `must_implement` | Verifies structural inheritance/implementation in the graph |
| Prevent cross-module dependency cycles | `forbid_cycles` | Enforces DAG hygiene across declared zones |

## Precision rules (avoiding false positives)

1. **Always scope with `zones` or `paths`:** Exclude canonical owners, parsers, CLI argument handlers, and test directories (`from: { zones: [app], exclude_paths: ["src/parsers/**"] }`).
2. **Use `ast_pattern` combinators instead of loose substrings:** Combine `any_of` with `not`, `inside`, and `has` to exclude legitimate call sites on exact byte spans.
3. **Probe before writing:** Test candidate patterns live with `acdd ast grep '<pattern>' --lang <lang> --path <dir>` (or MCP `ast_grep_search`) before adding a rule.
4. **Ship inline `examples` (`fail`, `pass`, `skip`):** Every custom rule should prove what it catches, what it allows, and what it ignores via `acdd lint eval --rule <ID>`.
5. **Start at `warn`, promote to `error` after a clean sweep:** Run `acdd lint --rule <ID>` on the live repository; promote to `severity: error` once every finding is real or remediated.

## Recipes for any repository

### 1. Forbid branching on rendered error text

Catch code that matches substring text of formatted errors instead of typed error codes or enums (Rust, Python, TypeScript/JavaScript):

```yaml
rules:
  - id: ARCH-NO-ERROR-TEXT-MATCH-RS
    severity: error
    kind: ast_pattern
    languages: [rust]
    from: { paths: ["src/**", "crates/**"] }
    ast_pattern:
      any_of:
        - '$ERR.to_string().contains($LIT)'
        - 'format!("{}", $ERR).contains($LIT)'
    message: "Do not branch on rendered error strings; match a typed error enum or code."
    fix: "Match on the error variant or expose a typed error code method."
    examples:
      fail:
        - name: contains_on_error_string
          files:
            - path: src/handler.rs
              code: 'fn f(err: std::io::Error) -> bool { err.to_string().contains("not found") }'
      pass:
        - name: typed_error_kind
          files:
            - path: src/handler.rs
              code: 'fn f(err: std::io::Error) -> bool { err.kind() == std::io::ErrorKind::NotFound }'
```

```yaml
  - id: ARCH-NO-ERROR-TEXT-MATCH-TS
    severity: error
    kind: ast_pattern
    languages: [typescript, javascript]
    from: { paths: ["src/**"] }
    ast_pattern:
      any_of:
        - '$ERR.message.includes($LIT)'
        - '$ERR.message.startsWith($LIT)'
        - 'String($ERR).includes($LIT)'
    message: "Do not branch on Error.message text; check error.code or instanceof."
    fix: "Use a typed error subclass or structured error.code."
```

### 2. Enforce a single owner for subprocess, HTTP, or database access

Keep `Command::new`, `subprocess.run`, or raw SQL/HTTP clients confined to one owner module:

```yaml
zones:
  app: ["src/**"]
  git_owner: ["src/infra/git.rs"]

rules:
  - id: ARCH-GIT-SINGLE-OWNER
    severity: error
    kind: ast_pattern
    languages: [rust]
    from:
      zones: [app]
      exclude_zones: [git_owner]
    ast_pattern:
      any_of:
        - 'Command::new("git")'
        - 'std::process::Command::new("git")'
      not: 'Command::new("git").arg("--version")'
    message: "Only src/infra/git.rs may invoke git subprocesses."
    fix: "Route git operations through the canonical helper in src/infra/git.rs."
```

For Python or TypeScript, swap `languages` and `ast_pattern` (for example `subprocess.run($$$ARGS)` / `child_process.exec($$$ARGS)`), or use `kind: single_owner` when the boundary is an imported module/package.

### 3. Prevent ad-hoc file-extension or role checks outside the canonical classifier

Instead of a noisy global string-literal heuristic that flags every parser, guard the specific zone where ad-hoc checks keep reappearing:

```yaml
rules:
  - id: ARCH-USE-CANONICAL-FILE-ROLES
    severity: error
    kind: ast_pattern
    languages: [python]
    from:
      paths: ["app/**"]
      exclude_paths: ["app/core/file_roles.py"]
    ast_pattern:
      any_of:
        - '$P.endswith(".py")'
        - '$P.endswith("_test.py")'
        - '$P.startswith("tests/")'
    message: "Do not hardcode file-role path checks outside app/core/file_roles.py."
    fix: "Call classify_path() from app.core.file_roles."
```

### 4. Block debug prints or unsafe shortcuts in production code

```yaml
rules:
  - id: ARCH-NO-DEBUG-PRINTS
    severity: error
    kind: ast_pattern
    languages: [typescript, javascript]
    from:
      paths: ["src/**"]
      exclude_paths: ["src/cli/**"]
    ast_pattern:
      any_of:
        - 'console.log($$$ARGS)'
        - 'console.debug($$$ARGS)'
    message: "Use the structured logger instead of console.log in production modules."
    fix: "Import logger from src/logging and emit a structured event."
```

## Authoring workflow (for humans and agents)

1. **Discover the exact AST shape** with `acdd ast grep '<pattern>' --lang <lang> --path <dir>`.
2. **Define zones once** in `.acdd/lint/zones.yaml` and add the rule to `.acdd/lint/<topic>.yaml` (or an `acdd-rule` fenced block inside the owning ADR).
3. **Run fixture evaluation** in memory (no index rebuild needed):
   ```sh
   acdd lint eval --rule <RULE_ID>
   ```
4. **Run against the live repository** to check for false positives:
   ```sh
   acdd lint --rule <RULE_ID>
   ```
5. **Validate schemas and documentation links:**
   ```sh
   acdd validate
   acdd docs check
   ```

See [Workspace configuration](configuration.md) for the full `.acdd/lint/*.yaml` schema and [MCP tools](mcp-tools.md#built-in-lint-rule-ids) for the built-in rule catalog.
