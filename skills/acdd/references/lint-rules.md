# Authoring Repository Lint Rules

Use this guide in any ACDD-enabled repository to turn recurring bugs, architectural boundaries, or agent anti-patterns into fast, noise-free declarative rules in `.acdd/lint/*.yaml` or Markdown `acdd-rule` blocks.

## Pick the right primitive

- **Dependency / layer boundaries:** `allow_only_dependencies`, `forbid_dependency`, `forbid_cycles`.
- **Single canonical owner (module/package):** `single_owner` or `boundary_entry`.
- **Contract / trait enforcement:** `must_implement`.
- **Code-pattern anti-pattern guards** (error-string matching, ad-hoc extension/role checks, raw subprocess/SQL/HTTP calls, debug prints): `ast_pattern` with `any_of`, `not`, `inside`, `has` and scoped `from.zones` / `from.paths` / `exclude_paths`.

Avoid writing broad heuristic rules over all string literals: they flood parsers, CLI handlers, and serializers with false positives. Scope `ast_pattern` rules to the exact zones and shapes that matter.

## 5-step agent workflow

1. **Probe the pattern live** before writing YAML:
   ```sh
   acdd ast grep '$ERR.to_string().contains($LIT)' --lang rust --path src/
   ```
   (MCP equivalent: `ast_grep_search(pattern=..., language=..., path=...)`.)
2. **Declare or reuse zones** in `.acdd/lint/zones.yaml` so rules stay decoupled from raw globs.
3. **Write the rule with inline `examples`** (`fail`, `pass`, optional `skip`) in `.acdd/lint/<topic>.yaml` (or an `acdd-rule` block in the owning ADR):
   ```yaml
   rules:
     - id: ARCH-NO-RAW-SUBPROCESS
       severity: warn   # promote to error after verifying zero false positives
       kind: ast_pattern
       languages: [python]
       from:
         zones: [app]
         exclude_zones: [process_owner]
       ast_pattern:
         any_of:
           - 'subprocess.run($$$ARGS)'
           - 'subprocess.Popen($$$ARGS)'
         not: 'subprocess.run(["git", "--version"])'
       message: "Route subprocess execution through the canonical process owner."
       fix: "Call run_checked() from app.infra.process."
       examples:
         fail:
           - name: direct_subprocess_run
             files:
               - path: app/service.py
                 code: "import subprocess\ndef f():\n    subprocess.run(['ls'])\n"
         pass:
           - name: canonical_wrapper
             files:
               - path: app/service.py
                 code: "from app.infra.process import run_checked\ndef f():\n    run_checked(['ls'])\n"
   ```
4. **Verify rule fixtures in memory** (fast, no rebuild):
   ```sh
   acdd lint eval --rule ARCH-NO-RAW-SUBPROCESS
   ```
5. **Verify on the live repo and validate config:**
   ```sh
   acdd lint --rule ARCH-NO-RAW-SUBPROCESS
   acdd validate
   ```

## Common high-signal recipes

- **No error-text substring branching:** `ast_pattern` with `any_of` over `$ERR.to_string().contains($LIT)` (Rust), `$ERR.message.includes($LIT)` / `String($ERR).includes($LIT)` (TS/JS), or `str($ERR)` comparisons (Python), scoped to production paths.
- **No ad-hoc path/extension classifiers:** `ast_pattern` matching `$P.endswith(".ext")` / `$P.starts_with("dir/")` with `exclude_paths` on the canonical classifier module.
- **No debug prints / panics in production:** `ast_pattern` matching `console.log($$$ARGS)`, `print($$$ARGS)`, or `dbg!($$$ARGS)` scoped to production zones (excluding CLI/bin entrypoints).
- **Single owner for I/O, Git, or SQL:** `single_owner` (import-level) or `ast_pattern` (call-level) with `exclude_zones: [<owner_zone>]`.

For the complete reference and multi-language examples, see `docs/reference/lint-rule-recipes.md` (website: `/docs/lint/rule-recipes/`).
