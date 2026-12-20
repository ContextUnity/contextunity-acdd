//! Built-in lint rule declarations: closed rule ids, option declarations, and the built-in rule table.

use crate::closed_enums::{LintCategory, LintSeverity};
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::subsystems::SUBSYSTEMS;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

closed_lint_enum! {
    /// Catalog kind of a built-in rule: `builtin` for embedded pack rules, otherwise the engine family.
    pub enum BuiltinRuleKind {
        Builtin => "builtin",
        BuiltinSyntax => "builtin_syntax",
        BuiltinDiff => "builtin_diff",
        BuiltinDuplicates => "builtin_duplicates",
        BuiltinGraph => "builtin_graph",
        BuiltinCycles => "builtin_cycles",
        BuiltinDocs => "builtin_docs",
    }
}

closed_lint_enum! {
    /// Closed handle of every built-in rule, in [`BUILTIN_RULES`] order: the id every emitter and settings lookup uses.
    pub enum BuiltinRuleId {
        SyntaxParse => "syntax.parse",
        SyntaxFactBudgetExceeded => "syntax.fact_budget_exceeded",
        SyntaxIntraCrateTypeHomonym => "syntax.intra_crate_type_homonym",
        SyntaxFileProdLinesExceeded => "syntax.file_prod_lines_exceeded",
        SyntaxTestFileLinesExceeded => "syntax.test_file_lines_exceeded",
        SyntaxTestFunctionLinesExceeded => "syntax.test_function_lines_exceeded",
        SyntaxCognitiveComplexityExceeded => "syntax.cognitive_complexity_exceeded",
        SyntaxWeakenedAssertion => "syntax.weakened_assertion",
        SyntaxSuppressionGrowth => "syntax.suppression_growth",
        SyntaxSpecialCase => "syntax.special_case",
        SyntaxTestWithoutProductionPath => "syntax.test_without_production_path",
        SyntaxReachableStub => "syntax.reachable_stub",
        SyntaxAlwaysTrueEquality => "syntax.always_true_equality",
        SyntaxSwallowedError => "syntax.swallowed_error",
        SyntaxTestStrength => "syntax.test_strength",
        DesignDepthTangle => "arch.design_depth.tangle",
        DesignDepthShallowModule => "arch.design_depth.shallow_module",
        DesignDepthWideDirectory => "arch.design_depth.wide_directory",
        DesignDepthFieldLeak => "arch.design_depth.field_leak",
        DesignDepthPassThrough => "arch.design_depth.pass_through",
        DesignDepthTestOnlyParam => "arch.design_depth.test_only_param",
        DesignDepthOverWideVisibility => "arch.design_depth.over_wide_visibility",
        UnresolvedImport => "arch.unresolved_import",
        DuplicatesExact => "duplicates.exact",
        DuplicatesBlock => "duplicates.block",
        DuplicatesSimilar => "duplicates.similar",
        DuplicatesReuseHint => "duplicates.reuse_hint",
        DuplicatesParallelHelper => "duplicates.parallel_helper",
        DeadTailsUnreachable => "dead_tails.unreachable",
        DeadTailsPhantomTested => "dead_tails.phantom_tested",
        DeadTailsDanglingCall => "dead_tails.dangling_call",
        DeadTailsUnusedPublicApi => "dead_tails.unused_public_api",
        CyclesScc => "cycles.scc",
        DocsStoredError => "docs.stored_error",
        DocsBrokenSymbolClaim => "docs.broken_symbol_claim",
        DocsStaleSymbolRange => "docs.stale_symbol_range",
        DocsDuplicateInvariant => "docs.duplicate_invariant",
        DocsOrphanInvariant => "docs.orphan_invariant",
        DocsInvalidArchRule => "docs.invalid_arch_rule",
        DocsDuplicateRuleId => "docs.duplicate_rule_id",
        DocsUnusedArchZone => "docs.unused_arch_zone",
    }
}

impl BuiltinRuleId {
    /// Resolve a `settings:` key to its built-in rule, or fail with the list of valid ids.
    pub(super) fn resolve(id: &str) -> Result<Self, AcddError> {
        id.parse().map_err(|_| {
            let ids: Vec<&str> = BUILTIN_RULES.iter().map(|d| d.id).collect();
            AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings key '{id}' is not a built-in rule id; repository rules (.acdd/lint entries and acdd-rule blocks) are configured in their own entry. Built-in rule ids: {}", ids.join(", ")))
        })
    }

    /// Declaration of this rule (`BUILTIN_RULES` lists the rules in variant order).
    pub fn decl(self) -> &'static RuleDecl {
        &BUILTIN_RULES[self as usize]
    }
}

closed_lint_enum! {
    /// Closed handle of every named rule option declared by a built-in rule.
    pub enum RuleOption {
        MaxFileProdLines => "max_file_prod_lines",
        MaxFileProdLinesError => "max_file_prod_lines_error",
        MaxTestFileLines => "max_test_file_lines",
        MaxTestFunctionLines => "max_test_function_lines",
        MaxCognitiveComplexity => "max_cognitive_complexity",
        MaxCognitiveComplexityCeiling => "max_cognitive_complexity_ceiling",
        MaxMembers => "max_members",
        MinExternalFns => "min_external_fns",
        MaxEntries => "max_entries",
        GuardedTypes => "guarded_types",
        MaxLines => "max_lines",
        MinLines => "min_lines",
        MinSimilarPercent => "min_similar_percent",
        MinCallees => "min_callees",
        HarnessRoots => "harness_roots",
        Zones => "zones",
    }
}

/// Declared type and default of one named rule option (counts are integers `>= 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
    /// Count with a declared default.
    Count(usize),
    /// Count that is unset unless configured.
    CountOptional,
    /// Count that must be configured whenever the rule is enabled.
    CountRequired,
    /// Percentage in `0..=100` with a declared default.
    Percent(usize),
    /// List of non-empty names (empty by default).
    Names,
    /// List of declared zone names, checked against the merged zones (empty by default).
    Zones,
}

/// One named option declared by a built-in rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionDecl {
    pub name: RuleOption,
    pub kind: OptionKind,
    /// Inclusive upper bound of a count value (counts are `>= 1`).
    pub max: usize,
}

impl OptionDecl {
    /// Human-readable accepted value shape, shared by every option diagnostic.
    pub(super) fn expected(&self) -> String {
        match self.kind {
            OptionKind::Names => "a list of non-empty strings".to_owned(),
            OptionKind::Zones => "a list of declared zone names".to_owned(),
            OptionKind::Percent(_) => "an integer percentage in 0..=100".to_owned(),
            _ => format!("an integer in 1..={}", self.max),
        }
    }

    /// Check `value` against the declared type and bounds.
    pub(super) fn accepts(&self, value: &OptionValue) -> bool {
        match (self.kind, value) {
            (OptionKind::Names | OptionKind::Zones, OptionValue::Names(names)) => {
                names.iter().all(|n| !n.trim().is_empty())
            }
            (OptionKind::Names | OptionKind::Zones, _)
            | (_, OptionValue::Names(_) | OptionValue::Invalid) => false,
            (OptionKind::Percent(_), OptionValue::Count(n)) => *n <= 100,
            (_, OptionValue::Count(n)) => (1..=self.max).contains(n),
        }
    }
}

/// Declaration of one built-in rule: category, common defaults, options, and constraints.
#[derive(Debug, Clone, Copy)]
pub struct RuleDecl {
    pub id: &'static str,
    pub category: LintCategory,
    /// Catalog kind (`builtin` for embedded pack rules, otherwise the engine family).
    pub kind: BuiltinRuleKind,
    pub enabled: bool,
    pub severity: LintSeverity,
    pub invariant: Option<&'static str>,
    pub description: &'static str,
    pub fix: &'static str,
    pub options: &'static [OptionDecl],
    /// `(option, floor_option)` pairs: when `option` is set it must be `>=` the effective `floor_option`.
    pub at_least: &'static [(RuleOption, RuleOption)],
}

const fn rule(
    id: &'static str,
    category: LintCategory,
    kind: BuiltinRuleKind,
    severity: LintSeverity,
    invariant: Option<&'static str>,
    description: &'static str,
    fix: &'static str,
) -> RuleDecl {
    RuleDecl {
        id,
        category,
        kind,
        enabled: true,
        severity,
        invariant,
        description,
        fix,
        options: &[],
        at_least: &[],
    }
}

const fn count(name: RuleOption, kind: OptionKind) -> OptionDecl {
    OptionDecl {
        name,
        kind,
        max: MAX_COUNT,
    }
}

/// Minimum statement count of a callable considered by duplicate detection (`min_lines` default).
pub const DUPLICATE_MIN_LINES: usize = 5;
/// Statement similarity percentage at which callables cluster as `duplicates.similar` (default).
pub const DUPLICATE_SIMILAR_PERCENT: usize = 80;
/// Statement similarity percentage at which a cross-file candidate becomes a `duplicates.reuse_hint` (default).
pub const DUPLICATE_HINT_PERCENT: usize = 45;
/// Minimum callee count of a callable considered by `duplicates.parallel_helper` (`min_callees` default).
const PARALLEL_HELPER_MIN_CALLEES: usize = 4;
/// Share of the larger callee set two callables must have in common for `duplicates.parallel_helper` (default).
const PARALLEL_HELPER_PERCENT: usize = 80;
/// Default upper bound of a count option.
const MAX_COUNT: usize = 1_000_000;
/// Upper bound of cognitive complexity options (eval fixtures are generated at the configured score).
const MAX_COGNITIVE: usize = 1_000;

use LintCategory::{Arch, Cycles, DeadTails, Docs, Duplicates, Syntax};
use LintSeverity::{Error, Warn};

const PACK: &str = "INV-BUILTIN-RULE-PACK";
const DEPTH: &str = "INV-DESIGN-DEPTH-LINTS";
const NO_SHIMS: &str = "INV-NO-DEAD-CODE-SHIMS";

/// The closed set of built-in rules; the single source of built-in rule ids and their defaults.
#[rustfmt::skip]
pub(super) const BUILTIN_RULES: &[RuleDecl] = &[
    rule("syntax.parse", Syntax, BuiltinRuleKind::BuiltinSyntax, Error, None, "Tree-sitter parse error in admitted source file.", "Fix the syntax error at the reported line and column."),
    rule("syntax.fact_budget_exceeded", Syntax, BuiltinRuleKind::BuiltinSyntax, Warn, None, "Callable exceeds ValueFlow extraction fact budget.", "Split the oversized function into smaller cohesive helpers."),
    rule("syntax.intra_crate_type_homonym", Syntax, BuiltinRuleKind::BuiltinSyntax, Warn, None, "Duplicate nominal type name within the same crate/module scope.", "Rename or consolidate duplicate type definitions."),
    RuleDecl {
        enabled: false,
        options: &[count(RuleOption::MaxFileProdLines, OptionKind::CountRequired), count(RuleOption::MaxFileProdLinesError, OptionKind::CountOptional)],
        at_least: &[(RuleOption::MaxFileProdLinesError, RuleOption::MaxFileProdLines)],
        ..rule("syntax.file_prod_lines_exceeded", Syntax, BuiltinRuleKind::BuiltinSyntax, Warn, None, "File exceeds configured production line ratchet.", "Split the file along domain seams.")
    },
    RuleDecl {
        options: &[count(RuleOption::MaxTestFileLines, OptionKind::Count(1500))],
        ..rule("syntax.test_file_lines_exceeded", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Test source file exceeds the configured line limit.", "Split the test file along behavior seams into table-driven matrices.")
    },
    RuleDecl {
        options: &[count(RuleOption::MaxTestFunctionLines, OptionKind::Count(500))],
        ..rule("syntax.test_function_lines_exceeded", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Test callable spans more lines than the configured limit.", "Split the test into table-driven rows or shared helpers.")
    },
    RuleDecl {
        options: &[OptionDecl { max: MAX_COGNITIVE, ..count(RuleOption::MaxCognitiveComplexity, OptionKind::Count(20)) }, OptionDecl { max: MAX_COGNITIVE, ..count(RuleOption::MaxCognitiveComplexityCeiling, OptionKind::CountOptional) }],
        at_least: &[(RuleOption::MaxCognitiveComplexityCeiling, RuleOption::MaxCognitiveComplexity)],
        ..rule("syntax.cognitive_complexity_exceeded", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production callable cognitive complexity exceeds the configured ratchet limit.", "Decompose deeply nested control flow into cohesive domain helpers.")
    },
    rule("syntax.weakened_assertion", Syntax, BuiltinRuleKind::BuiltinDiff, Warn, Some("INV-DIFF-SCOPED-LINT"), "Test whose assertions were removed, relaxed, re-expected, or skipped while the same diff changes production code.", "Restore the removed or relaxed assertions, or state why the contract changed; remove added skip/ignore markers."),
    rule("syntax.suppression_growth", Syntax, BuiltinRuleKind::BuiltinDiff, Warn, Some("INV-DIFF-SCOPED-LINT"), "Diagnostic suppression (lint, type-check, or warning) added without a stated reason vs diff baseline.", "Fix the underlying diagnostic, or give the suppression its reason in the form the language supports."),
    rule("syntax.special_case", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production code reads a test-environment flag, or branches on a literal that a strict test assertion expects while no config file or other production owner holds it.", "Implement the general behavior, or move the literal into configuration owned by one production module; never detect the test environment in production."),
    RuleDecl {
        options: &[count(RuleOption::HarnessRoots, OptionKind::Names)],
        ..rule("syntax.test_without_production_path", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Test case whose closure over confirmed call and reference edges reaches no production callable (closures reaching harness_roots or uncertain/unresolved/truncated call sites are skipped).", "Call the production code under test, or list the process harness that drives it under 'harness_roots'.")
    },
    rule("syntax.reachable_stub", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production callable carrying a profile-declared stub marker or constant-returning body reachable from a production entrypoint (feature-gated and test-only stubs are skipped).", "Implement the production behavior, remove the unreachable stub, or gate it behind a declared feature flag."),
    rule("syntax.always_true_equality", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Profile-declared equality method whose body returns a constant literal or never reads its other-operand parameter.", "Compare the relevant fields against the other operand instead of returning a constant or ignoring it."),
    rule("syntax.swallowed_error", Syntax, BuiltinRuleKind::Builtin, Warn, Some("INV-ERROR-DISCARD-EXPLICIT"), "Fallible error result discarded without propagation, handling, or a reasoned explicit-discard marker, or an empty/log-only error handler.", "Propagate the error, handle it meaningfully, or add a profile-declared explicit-discard comment with a reason (e.g. `allow-discard: <why>`)."),
    rule("syntax.test_strength", Syntax, BuiltinRuleKind::Builtin, Warn, Some("INV-TESTS-ASSERT-BEHAVIOR"), "Test asserts only presence/success, contains no assertion (including helper credit), or performs a wall-clock sleep (directly or via a reached test helper).", "Assert an observable value alongside any presence check, add an assertion, or replace the sleep with a deterministic wait."),
    RuleDecl {
        options: &[count(RuleOption::MaxMembers, OptionKind::Count(7))],
        ..rule("arch.design_depth.tangle", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Cross-module dependency cycle or oversized intra-module SCC detected.", "Break circular module dependencies or extract shared abstractions into a lower layer.")
    },
    RuleDecl {
        options: &[count(RuleOption::MinExternalFns, OptionKind::Count(7))],
        ..rule("arch.design_depth.shallow_module", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Module exposes more externally called callables than it hides.", "Deepen the module behind a narrower facade or merge pass-through helpers.")
    },
    RuleDecl {
        options: &[count(RuleOption::MaxEntries, OptionKind::Count(15))],
        ..rule("arch.design_depth.wide_directory", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Directory contains too many non-generated, non-stub source entries.", "Group related files into cohesive subdirectories.")
    },
    RuleDecl {
        options: &[count(RuleOption::GuardedTypes, OptionKind::Names)],
        ..rule("arch.design_depth.field_leak", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Type field is mutated directly from outside its owning type.", "Encapsulate field mutations inside methods on the owning type.")
    },
    RuleDecl {
        options: &[count(RuleOption::MaxLines, OptionKind::Count(5))],
        ..rule("arch.design_depth.pass_through", Arch, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production callable forwards parameters in a single delegation call without adding logic.", "Inline the pass-through wrapper into callers or deepen it with meaningful domain logic.")
    },
    rule("arch.design_depth.test_only_param", Arch, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production callable parameter is only ever passed from test callers.", "Remove the test-only parameter or inject the test seam through an explicit production dependency/trait."),
    rule("arch.design_depth.over_wide_visibility", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Public item whose every consumer sits inside its own package source root.", "Narrow the item to `pub(crate)`, `pub(super)`, or private."),
    rule("arch.unresolved_import", Arch, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Import resolves to no workspace symbol, is no standard-library module, and names no dependency of the nearest manifest.", "Declare the package in the nearest manifest, fix the import path, or remove the import."),
    rule("duplicates.exact", Duplicates, BuiltinRuleKind::BuiltinDuplicates, Warn, Some(NO_SHIMS), "Identical normalized AST statement clone across symbols or files (error when a group member changed in the diff scope).", "Extract a shared canonical helper or parameterize the differences."),
    rule("duplicates.block", Duplicates, BuiltinRuleKind::BuiltinDuplicates, Warn, Some(NO_SHIMS), "Shared contiguous statement block clone across symbols or files.", "Extract a shared canonical helper or parameterize the differences."),
    RuleDecl {
        options: &[count(RuleOption::MinLines, OptionKind::Count(DUPLICATE_MIN_LINES)), count(RuleOption::MinSimilarPercent, OptionKind::Percent(DUPLICATE_SIMILAR_PERCENT))],
        ..rule("duplicates.similar", Duplicates, BuiltinRuleKind::BuiltinDuplicates, Warn, Some(NO_SHIMS), "Near-identical asymmetric AST statement clone across symbols or files (error when a group member changed in the diff scope).", "Extract a shared canonical helper or parameterize the differences.")
    },
    RuleDecl {
        options: &[count(RuleOption::MinSimilarPercent, OptionKind::Percent(DUPLICATE_HINT_PERCENT))],
        ..rule("duplicates.reuse_hint", Duplicates, BuiltinRuleKind::BuiltinDuplicates, Warn, None, "Cross-package semantic duplicate reuse hint in diff scope.", "Reuse the existing canonical owner instead of reimplementing.")
    },
    RuleDecl {
        options: &[count(RuleOption::MinCallees, OptionKind::Count(PARALLEL_HELPER_MIN_CALLEES)), count(RuleOption::MinSimilarPercent, OptionKind::Percent(PARALLEL_HELPER_PERCENT))],
        ..rule("duplicates.parallel_helper", Duplicates, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production callable whose callee set strongly overlaps an existing owner's callee set.", "Reuse or extend the existing owner instead of adding a parallel helper over the same callees.")
    },
    rule("dead_tails.unreachable", DeadTails, BuiltinRuleKind::BuiltinGraph, Warn, Some(NO_SHIMS), "Production callable is unreachable from entrypoints, exports, framework subclass_entrypoints, or planned_seams.", "Remove the unreachable callable or wire it from a live entrypoint, export, or status: planned spec."),
    rule("dead_tails.phantom_tested", DeadTails, BuiltinRuleKind::BuiltinGraph, Warn, Some(NO_SHIMS), "Production callable is reachable only from tests.", "Remove the test-only production callable or connect it to a production caller."),
    rule("dead_tails.dangling_call", DeadTails, BuiltinRuleKind::BuiltinGraph, Error, Some(NO_SHIMS), "Unresolved internal reference or call.", "Fix the unresolved internal reference or declare the missing target."),
    RuleDecl {
        enabled: false,
        ..rule("dead_tails.unused_public_api", DeadTails, BuiltinRuleKind::BuiltinGraph, Error, Some(NO_SHIMS), "Unused or test-only public export or item.", "Remove or narrow visibility of the unused public item, or defer it via planned_seams.")
    },
    rule("cycles.scc", Cycles, BuiltinRuleKind::BuiltinCycles, Warn, None, "Strongly connected call or import cycle across modules.", "Break the dependency cycle by inverting or extracting a shared leaf module."),
    rule("docs.stored_error", Docs, BuiltinRuleKind::BuiltinDocs, Error, None, "Indexing error stored for a non-archive Markdown/MDX document.", "Fix the document frontmatter or markup that failed to index."),
    rule("docs.broken_symbol_claim", Docs, BuiltinRuleKind::BuiltinDocs, Error, None, "Code claim resolves to no indexed declaration in its target file.", "Correct the symbol name or link target, or remove the stale claim."),
    rule("docs.stale_symbol_range", Docs, BuiltinRuleKind::BuiltinDocs, Warn, None, "Symbol claim line range no longer matches the indexed declaration.", "Refresh or drop the `#L<start>-L<end>` range on the symbol link."),
    rule("docs.duplicate_invariant", Docs, BuiltinRuleKind::BuiltinDocs, Error, None, "Invariant ID declared in more than one document.", "Keep one canonical `INV-*` declaration and reference it elsewhere."),
    rule("docs.orphan_invariant", Docs, BuiltinRuleKind::BuiltinDocs, Warn, None, "Invariant has no verified `governs` link or enforcing `acdd-rule`.", "Link a verified symbol to the invariant or add an enforcing `acdd-rule` block."),
    rule("docs.invalid_arch_rule", Docs, BuiltinRuleKind::BuiltinDocs, Error, None, "`acdd-rule` block fails ArchRuleSpec validation.", "Fix the `acdd-rule` YAML so it satisfies the ArchRuleSpec schema."),
    rule("docs.duplicate_rule_id", Docs, BuiltinRuleKind::BuiltinDocs, Error, None, "`acdd-rule` ID is already declared by another rule.", "Rename the rule to a unique ID or remove the duplicate declaration."),
    rule("docs.unused_arch_zone", Docs, BuiltinRuleKind::BuiltinDocs, Warn, None, "Declared zone is referenced by no rule selector.", "Remove the unused zone or reference it from a rule's zones, from, or to."),
];

/// Removed top-level lint file keys and the `settings:` replacement each one fails closed with.
pub(super) const REMOVED_KEYS: &[(&str, &str)] = &[
    ("complexity", "configure syntax.fact_budget_exceeded, syntax.intra_crate_type_homonym, syntax.file_prod_lines_exceeded (enabled: true plus max_file_prod_lines / max_file_prod_lines_error), and syntax.cognitive_complexity_exceeded (max_cognitive_complexity / max_cognitive_complexity_ceiling) under 'settings:' keyed by rule id; severity and invariant move to the same entries"),
    ("design_depth", "configure arch.design_depth.tangle (max_members), .shallow_module (min_external_fns), .wide_directory (max_entries), .field_leak (guarded_types), .pass_through (max_lines), and .test_only_param under 'settings:' keyed by rule id; 'enabled: false' replaces the family and per-rule disable toggles"),
    ("disabled_rules", "set 'enabled: false' on the exact rule id under 'settings:'"),
    ("unused_public_api", "set 'enabled: true' on dead_tails.unused_public_api under 'settings:'"),
];

impl RuleDecl {
    /// Return the declaration of built-in rule `id`.
    pub fn find(id: &str) -> Option<&'static Self> {
        BUILTIN_RULES.iter().find(|decl| decl.id == id)
    }

    /// Open-ended dotted id namespaces (id up to its last `.`, inclusive) of the built-in rules.
    pub fn namespaces() -> impl Iterator<Item = &'static str> {
        BUILTIN_RULES
            .iter()
            .filter_map(|decl| decl.id.rfind('.').map(|dot| &decl.id[..=dot]))
    }

    /// Validate a repository rule id: non-empty and not reserved by a built-in rule.
    pub fn validate_repository_rule_id(id: &str) -> Result<(), AcddError> {
        if id.trim().is_empty() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "arch rule 'id' must not be empty",
            ));
        }
        match Self::find(id) {
            Some(_) => Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("duplicate rule id '{id}': it is a built-in rule id; rename the repository rule (built-in rules are configured under 'settings:')"))),
            None => Ok(()),
        }
    }

    /// Return `true` for a non-rule key sharing a rule namespace (context lenses and check ids such as `docs.links`).
    pub fn is_non_rule_key(token: &str) -> bool {
        let Some((subsystem, key)) = token.split_once('.') else {
            return false;
        };
        SUBSYSTEMS.iter().any(|decl| {
            decl.name == subsystem
                && (decl.checks.iter().any(|check| check.name == key)
                    || decl.lenses.contains(&key)
                    || decl.retired_keys.contains(&key))
        })
    }
}

impl RuleDecl {
    /// Resolve the declared option `name` of a `settings:` entry, or fail listing the valid keys.
    pub(super) fn require_option(
        &self,
        name: &str,
        ctx: &str,
    ) -> Result<&'static OptionDecl, AcddError> {
        self.options
            .iter()
            .find(|opt| opt.name.as_str() == name)
            .ok_or_else(|| {
                let valid: Vec<&str> = COMMON_KEYS
                    .into_iter()
                    .chain(["examples"])
                    .chain(self.options.iter().map(|o| o.name.as_str()))
                    .collect();
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "unknown option '{name}' in {ctx}; valid keys: {}",
                        valid.join(", ")
                    ),
                )
            })
    }
}
/// Value of one rule option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum OptionValue {
    Count(usize),
    Names(Vec<String>),
    /// A value of no declared shape, kept so [`super::RuleSettings::validate`] words the rejection.
    #[serde(skip)]
    Invalid,
}

/// Keys every rule entry shares: the common settings.
pub(super) const COMMON_KEYS: [&str; 3] = ["enabled", "severity", "invariant"];
