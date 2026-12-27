---
id: plan-lint-rule-onboarding-workflow
title: 'Built-in Lint Rule Onboarding Workflow (author, baseline, enable, remediation plan)'
doc_type: plan
status: cancelled
cancellation_reason: "superseded by PLAN-004"
---

# Built-in Lint Rule Onboarding Workflow

> [!NOTE]
> Superseded in the `v0.10` 6-crate organ cutover by [`PLAN-004-lint-rule-onboarding-workflow.md`](../../backlog/PLAN-004-lint-rule-onboarding-workflow.md).

## 1. Problem

Introducing a new lint rule into a repository is currently a manual, multi-step procedure with no shared contract:

1. Write the rule (`acdd.yaml` / `.acdd/lint/*.yaml`) and prove it with `fix:` + `examples:` fixtures (`acdd lint eval`).
2. Measure what it reports on the live repository.
3. Record the existing findings as a baseline (allow-file) so enabling the rule does not break every gate.
4. Enable the rule at its target severity.
5. Turn the baselined findings into a tracked remediation plan so the baseline shrinks instead of fossilising.

Steps 2-5 are done ad hoc per repository (see the lint remediation milestones in `contextunity`, `contextunity-ext-commerce`, `contextunity-ext-kb`, and `traverse-pim`). Without a built-in flow, baselines are written without a remediation owner, and rules are enabled without proof that they match anything.

## 2. Goal

Ship a **built-in workflow** (embedded next to `code` and `hotfix`, selectable with `acdd start --goal "<rule>" --workflow rule_onboarding`) that drives one rule, or one batch of related rules, through the five steps above with gates and typed evidence.

## 3. Proposed gate sequence

| Gate | Responsibility | Evidence |
|---|---|---|
| `author` | Add or amend the rule with `fix:` and `examples:` fixtures. | `acdd lint eval --rule <ID>` passes; `acdd validate` reports no unmatched-selector warning for the rule. |
| `measure` | Run the rule over the live repository and group findings by path, zone, and owner. | Finding counts per rule and per directory; no source edits. |
| `baseline` | Record current findings through the existing allow-file owner so the rule can be enabled without failing gates. | Allow-file diff limited to the new rule; re-run shows zero new findings. |
| `enable` | Turn the rule on at its target severity. | `acdd lint` exits per the target severity; `acdd lint --list-rules` shows the rule as active. |
| `remediation_plan` | Generate a plan under `docs/plans/` (or a task block in an existing milestone) that groups baselined findings into bounded fix tasks. | Plan passes `acdd validate`; every baselined finding group maps to a task. |

The baseline must be reversible: each task in the generated plan states which allow-file entries it removes.

## 4. Constraints

- **Single owner**: reuse the existing lint evaluation, allow-file writer, and catalog (`acdd lint --list-rules`) rather than adding a parallel registry or baseline format (`INV-SINGLE-OWNER`, `INV-RULE-CATALOG`).
- **Language- and repository-agnostic**: no repository names, zones, or languages in the generic workflow; repository specifics come from the repository's own rules and framework manifests.
- **Opt-in only**: no existing workflow changes behaviour; the new workflow is selected explicitly.
- **No silent baselines**: a baseline may only be written together with a remediation plan reference.

## 5. Documentation

- Describe the workflow, its gates, and a worked example in `docs/reference/workflows.md` and the lint guide (`docs/reference/` lint pages).
- Add the procedure to the `acdd` skill (`skills/acdd/`) so agents onboard rules through the workflow instead of hand-editing baselines.
- Regenerate the website lint pages (`website/sync-docs.py`).

## 6. Open questions

- Whether `remediation_plan` emits a standalone plan, task blocks appended to an existing milestone, or both.
- Whether `measure` and `baseline` should share a single gate.
- How baselines for rules scoped to a diff (`--staged`, `--changed`, `--base`) are represented.
- Target release line: after `v0.9.0`, alongside the `v0.10.0` milestones listed in `ROADMAP.md`.
