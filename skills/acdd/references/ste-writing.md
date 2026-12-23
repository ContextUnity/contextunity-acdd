# STE-inspired writing guide

Use this guide for `AGENTS.md` files, workflow `guidance`, skills, and technical documentation.
It adapts ASD-STE100 (Simplified Technical English) principles. It does not claim ASD-STE100 conformance.

## Sentences

- Write one instruction or one rule in each sentence.
- Use at most 20 words in a procedure sentence.
- Use at most 25 words in a descriptive sentence.
- Count each code span, path, or link as one word.
- Put a condition before its action: `If the check fails, stop.`
- Use a list for three or more parallel items.

## Verbs

- Use the active voice.
- Use affirmative imperatives to state what to do: `Run`, `Read`, `Use`, `Keep`.
- Reserve `Do not` and `Never` for mandatory prohibitions.
- Do not turn a default or heuristic into a hard prohibition. State the default and when another option applies: `Use A by default. Exception: use B when A is absent.`
- Do not use weak hedges such as `should`, `prefer`, `consider`, or `try to`.
- Use the present tense. State what the system is now and what to do.
- Do not write migration history or session narration.

## Terms

- Give each term one meaning.
- Use one term for each concept.
- Use the same term in every document. Do not add synonyms for a defined term.
- Define a term once, in its owner document. Link to that definition from other documents.

## Rule, exception, command

Separate these three parts. Do not join them with semicolons or nested parentheses.

- **Rule**: the default behavior.
- **Exception**: each condition that changes the rule.
- **Command**: the exact text to run, in a code span or code block.

Put the exception next to its rule. Name the reason only when it changes a decision.

## Format

- Two-part condition/action rules: use dense `- Trigger: verb + command/constraint.` bullets.
- Paragraphs that join several rules: split them into dense bullets.
- Two-column Markdown tables: use dense bullets instead.
- Markdown tables: reserve them for lookup matrices with 3 or more columns, for example `Operation | Flag | Default`.

## Preservation

Keep these items verbatim:

- Technical identifiers, symbol names, and tool names.
- Commands, CLI flags, and arguments.
- Paths, globs, and links.
- YAML keys and values.
- Error codes and invariant IDs.
- Numbers, limits, and comparison operators.
- Headings that are link targets, frontmatter, and HTML comment markers.

Do not replace a technical term with vague prose.
Do not remove a condition, safety guard, permission boundary, or exception to shorten a sentence.
Preserve rule strength. Keep optional actions optional. Keep mandatory actions mandatory.
If a sentence cannot meet the word limit without loss of meaning, keep the meaning.

## Before and after

| Pattern | Before | After |
| --- | --- | --- |
| Semicolon chain | `Run the linter before submit; fix errors, and never add an allow entry (unless the owner approves it).` | `Run the linter before submit. Fix every error. Do not add an allow entry. Exception: add an allow entry when the owner approves it.` |
| Weak verb | `You should prefer the indexed search and try to avoid grep.` | `Use the indexed search. Exception: use grep when the index is unavailable.` |
| Passive voice | `Scoped tests must be run by the builder.` | `The builder runs the scoped tests.` |
| Late condition | `Stop and ask the owner if the change needs a new dependency.` | `If the change needs a new dependency, stop and ask the owner.` |
| Mixed terms | `Claim the gate, then submit the step.` | `Claim the gate. Then submit the gate.` |
| History | `We moved validation to the core module, so callers now use it.` | `The core module owns validation. Call it from every consumer.` |
| Lost identifier | `Pass the budget option.` | `Pass --max-items 50.` |

## Validation checklist

- [ ] Every rule, exception, and guard in the old text exists in the new text.
- [ ] Commands, flags, paths, keys, error codes, and invariant IDs are unchanged.
- [ ] Every relative link and anchor resolves.
- [ ] YAML edits change prose values only.
- [ ] `acdd docs check` passes.
- [ ] `acdd validate` passes.
- [ ] `git diff --check` reports no errors.
