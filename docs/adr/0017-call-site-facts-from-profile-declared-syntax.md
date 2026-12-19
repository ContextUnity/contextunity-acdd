---
title: "ADR 0017: Call-Site Facts from Profile-Declared Syntax"
doc_type: adr
status: accepted
date: 2026-12-19
---

# ADR 0017: Call-Site Facts from Profile-Declared Syntax

## Status

Accepted. First task (`call-site-and-signature-facts`) of the `LS-006` language-facts milestone; later tasks extend the fact vocabulary the same way.

## Context

`pass_through` and `test_only_param` re-read source files and re-parsed call arguments from text (balanced-paren scanning, `kw=value` splitting, callee search by name). Lifetimes and char literals opened fake strings, `a < b` broke bracket depth, multi-line calls returned nothing, keyword syntax was a Python rule inside shared lint code, and one unreadable call dropped a whole callable. A second hardcoded fact (`call_arity`, fewest arity per callee name, straight-line callables only) hardcoded callee field names inside the shared walk. Return types were additionally scanned out of signature text in the writer.

## Decision

1. **Call sites are extraction facts.** `CallableMetricsTracker` records every body call during the shared single-pass walk and `CallableMetrics::publish` persists them as the `call_sites` node detail: callee name, start line, one slot per argument (the bare identifier it passes, `null` for any other expression), and keyword arguments with the identifier they pass. Calls in parameters, defaults, annotations, and return types are not recorded. A declared call that cannot be recorded (a parse error in its argument list, a callee or keyword name over the 128-byte name cap, or a callee that does not end in a name) has no site; its line is persisted in `call_sites_unrecorded` so a surviving same-line site never stands in for it, and other sites survive. A longer argument identifier is recorded as `null`. The site cap is enforced while collecting: once a callable exceeds it, its recorded sites are discarded, no further site is built, and it publishes only its own `call_sites_truncated` detail (never the ValueFlow `fact_limit_exceeded`); the consumers treat it as unrecorded (see 3).
2. **Call syntax is declared by the profile.** `SyntaxGrammarSpec::call_syntax` names, per call node kind, the callee and argument fields; `keyword_argument` names the keyword-argument kind for languages that have one, `callee_wrappers` unwraps generic callees (`foo::<T>`) through a declared field, and `lone_arguments` lists kinds that are one argument instead of a list. A callee that does not end in a name is not a site. The shared walk holds no node-kind or field-name literals for calls; a language without tables records no sites.
3. **Lints join facts, never text.** `pass_through` and `test_only_param` join a caller's sites to the `edge_occurrences` lines of the resolved caller/callee pair (loaded once beside the edges), so two calls to one callee survive and same-named callees on other lines are ignored. The shared join marks a line holding an unrecorded call as unknown. Two same-name calls on one line, an unknown line, or no recorded site at all prove nothing for either consumer: `pass_through` skips the pair, and `test_only_param` drops ambiguous or unknown test-side spots and unrecorded test callers while keeping the rest (production sites only suppress a finding, and an unknown production spot or unrecorded production caller exempts the callee). `pass_through` counts an argument as forwarded only when it is one of the identifiers the wrapper.s parameters bind, published by the profile as the `param_bindings` detail from the shared AST binding owner (`ast::bindings`: `{ a: b }` and `{ "k": b }` bind `b`, `{ a = fallback }` binds only `a`, `ref mut x` binds `x`); a profile that publishes none falls back to exact parameter-name equality. The lint does no lexing. Neither lint reads source.
4. **Return types come from typed facts only.** Profiles supply the declared type as `SymbolMetadata::return_type` (Go `result`, Kotlin `: T`, TypeScript and Rust annotations, kept whole for async callables such as `Promise<Widget>` or a Rust `async fn` whose flow return is `Unknown`); extraction persists it as the `return_type` detail, and the writer falls back to typed flow returns. The writer no longer scans signature text.
5. The previous `call_arity` detail and the text scanners are deleted, not wrapped. Resolution digests exclude `call_sites`, `call_sites_truncated`, and `call_sites_unrecorded`, which never change how references resolve.

Shared extraction and lint code read call syntax only through profile-declared tables and persisted facts: `design_depth` lints never read source text, and [`call_site`](../../crates/acdd-index/src/ast/fingerprints.rs) names no call node kinds or fields.
