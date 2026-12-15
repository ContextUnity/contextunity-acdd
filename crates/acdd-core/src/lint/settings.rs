//! Built-in lint rule declarations, the `settings:` override layer, and its single resolver.

use super::closed_enums::{LintCategory, LintSeverity};
use super::rule_examples::RuleExamples;
use crate::errors::{AcddError, ErrorCode};
use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use serde_yaml::Mapping;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::{Deref, DerefMut};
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
        SyntaxCognitiveComplexityExceeded => "syntax.cognitive_complexity_exceeded",
        SyntaxWeakenedAssertion => "syntax.weakened_assertion",
        DesignDepthTangle => "arch.design_depth.tangle",
        DesignDepthShallowModule => "arch.design_depth.shallow_module",
        DesignDepthWideDirectory => "arch.design_depth.wide_directory",
        DesignDepthFieldLeak => "arch.design_depth.field_leak",
        DesignDepthPassThrough => "arch.design_depth.pass_through",
        DesignDepthTestOnlyParam => "arch.design_depth.test_only_param",
        DuplicatesExact => "duplicates.exact",
        DuplicatesBlock => "duplicates.block",
        DuplicatesSimilar => "duplicates.similar",
        DuplicatesReuseHint => "duplicates.reuse_hint",
        SyntaxTextClassifier => "syntax.text_classifier",
        SyntaxErrorTextMatch => "syntax.error_text_match",
        DuplicatesClassifierOverlap => "duplicates.classifier_overlap",
        ArchLanguageHardcode => "arch.language_hardcode",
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
    fn resolve(id: &str) -> Result<Self, AcddError> {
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
        MaxCognitiveComplexity => "max_cognitive_complexity",
        MaxCognitiveComplexityCeiling => "max_cognitive_complexity_ceiling",
        MaxMembers => "max_members",
        MinExternalFns => "min_external_fns",
        MaxEntries => "max_entries",
        GuardedTypes => "guarded_types",
        MaxLines => "max_lines",
        MinLiteralTests => "min_literal_tests",
        MinOverlapPercent => "min_overlap_percent",
        MinLines => "min_lines",
        MinSimilarPercent => "min_similar_percent",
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
    fn expected(&self) -> String {
        match self.kind {
            OptionKind::Names => "a list of non-empty strings".to_owned(),
            OptionKind::Zones => "a list of declared zone names".to_owned(),
            OptionKind::Percent(_) => "an integer percentage in 0..=100".to_owned(),
            _ => format!("an integer in 1..={}", self.max),
        }
    }

    /// Check `value` against the declared type and bounds.
    fn accepts(&self, value: &OptionValue) -> bool {
        match (self.kind, value) {
            (OptionKind::Names | OptionKind::Zones, OptionValue::Names(names)) => {
                names.iter().all(|n| !n.trim().is_empty())
            }
            (OptionKind::Names | OptionKind::Zones, _) | (_, OptionValue::Names(_)) => false,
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
/// Default upper bound of a count option.
const MAX_COUNT: usize = 1_000_000;
/// Upper bound of cognitive complexity options (eval fixtures are generated at the configured score).
const MAX_COGNITIVE: usize = 1_000;

use LintCategory::{Arch, Cycles, DeadTails, Docs, Duplicates, Syntax};
use LintSeverity::{Error, Warn};

const PACK: &str = "INV-BUILTIN-RULE-PACK";
const DEPTH: &str = "INV-DESIGN-DEPTH-LINTS";
const NO_SHIMS: &str = "INV-NO-DEAD-CODE-SHIMS";
const HEURISTIC: &str = "INV-HEURISTIC-RULES-LANGUAGE-AGNOSTIC";

/// The closed set of built-in rules; the single source of built-in rule ids and their defaults.
#[rustfmt::skip]
const BUILTIN_RULES: &[RuleDecl] = &[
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
        options: &[OptionDecl { max: MAX_COGNITIVE, ..count(RuleOption::MaxCognitiveComplexity, OptionKind::Count(20)) }, OptionDecl { max: MAX_COGNITIVE, ..count(RuleOption::MaxCognitiveComplexityCeiling, OptionKind::CountOptional) }],
        at_least: &[(RuleOption::MaxCognitiveComplexityCeiling, RuleOption::MaxCognitiveComplexity)],
        ..rule("syntax.cognitive_complexity_exceeded", Syntax, BuiltinRuleKind::Builtin, Warn, Some(PACK), "Production callable cognitive complexity exceeds the configured ratchet limit.", "Decompose deeply nested control flow into cohesive domain helpers.")
    },
    rule("syntax.weakened_assertion", Syntax, BuiltinRuleKind::BuiltinDiff, Warn, Some("INV-DIFF-SCOPED-LINT"), "Changed test file removed, relaxed, or skipped assertions vs diff baseline.", "Restore removed/relaxed assertions or remove added skip/ignore markers."),
    RuleDecl {
        options: &[count(RuleOption::MaxMembers, OptionKind::Count(7))],
        ..rule("arch.design_depth.tangle", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Cross-module dependency cycle or oversized intra-module SCC detected.", "Break circular module dependencies or extract shared abstractions into a lower layer.")
    },
    RuleDecl {
        options: &[count(RuleOption::MinExternalFns, OptionKind::Count(7))],
        ..rule("arch.design_depth.shallow_module", Arch, BuiltinRuleKind::Builtin, Warn, Some(DEPTH), "Module exposes many externally called functions relative to hidden helpers.", "Deepen the module behind a narrower facade or merge pass-through helpers.")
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
        options: &[count(RuleOption::MinLiteralTests, OptionKind::Count(3))],
        ..rule("syntax.text_classifier", Syntax, BuiltinRuleKind::Builtin, Warn, Some(HEURISTIC), "Production callable decides through several string-literal prefix, suffix, substring, or equality tests.", "Replace the literal tests with a typed classification owned by one canonical module, or read the patterns from configuration.")
    },
    rule("syntax.error_text_match", Syntax, BuiltinRuleKind::Builtin, Warn, Some(HEURISTIC), "Production callable branches on string-literal tests of an error rendered as text.", "Return or match a typed error (an enum or error code) instead of testing the rendered message."),
    RuleDecl {
        options: &[OptionDecl { max: RuleDecl::MAX_STORED_STRING_TESTS, ..count(RuleOption::MinLiteralTests, OptionKind::Count(3)) }, OptionDecl { max: 100, ..count(RuleOption::MinOverlapPercent, OptionKind::Count(60)) }],
        ..rule("duplicates.classifier_overlap", Duplicates, BuiltinRuleKind::Builtin, Warn, Some(HEURISTIC), "Callables in different modules test strongly overlapping sets of string literals.", "Keep one canonical classifier and call it from the other module instead of repeating the literal set.")
    },
    RuleDecl {
        options: &[count(RuleOption::Zones, OptionKind::Zones)],
        ..rule("arch.language_hardcode", Arch, BuiltinRuleKind::Builtin, Warn, Some(HEURISTIC), "String literal in a configured zone equals a grammar node kind, keyword, language id, or profile-declared syntax token.", "Read the language knowledge from the language profile or loaded grammar instead of repeating it as a literal in language-agnostic code.")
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
const REMOVED_KEYS: &[(&str, &str)] = &[
    ("complexity", "configure syntax.fact_budget_exceeded, syntax.intra_crate_type_homonym, syntax.file_prod_lines_exceeded (enabled: true plus max_file_prod_lines / max_file_prod_lines_error), and syntax.cognitive_complexity_exceeded (max_cognitive_complexity / max_cognitive_complexity_ceiling) under 'settings:' keyed by rule id; severity and invariant move to the same entries"),
    ("design_depth", "configure arch.design_depth.tangle (max_members), .shallow_module (min_external_fns), .wide_directory (max_entries), .field_leak (guarded_types), .pass_through (max_lines), and .test_only_param under 'settings:' keyed by rule id; 'enabled: false' replaces the family and per-rule disable toggles"),
    ("disabled_rules", "set 'enabled: false' on the exact rule id under 'settings:'"),
    ("unused_public_api", "set 'enabled: true' on dead_tails.unused_public_api under 'settings:'"),
];

/// Documentation context lenses and workflow check ids that share the `docs.` rule namespace.
const NON_RULE_KEYS: &[&str] = &[
    "docs.adrs",
    "docs.instructions",
    "docs.invariants",
    "docs.links",
    "docs.specs",
    "docs.workspace_config",
];

impl RuleDecl {
    /// Literal tests stored per callable; overlap compares only stored literals, so its threshold is bounded by it.
    pub const MAX_STORED_STRING_TESTS: usize = 32;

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
        NON_RULE_KEYS.contains(&token)
    }
}

/// Decode an optional common setting that, when present, must hold a value (an explicit `null` fails).
fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Common settings (`enabled`, `severity`, `invariant`) held by every rule: built-in `settings:` entries
/// and repository rule entries (`.acdd/lint/` and `acdd-rule` blocks). Unset values take the source's
/// defaults at resolution (the built-in declaration, or enabled error severity for a repository rule).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommonSettings {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub severity: Option<LintSeverity>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub invariant: Option<String>,
}

impl CommonSettings {
    /// The single validator of common settings for every rule source.
    pub fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        match self.invariant.as_deref() {
            Some(v) if v.trim().is_empty() => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("{ctx}.invariant must not be empty when specified"),
            )),
            _ => Ok(()),
        }
    }

    /// Split the common keys out of one flat rule entry and decode them: the single decoder.
    fn split(mut entry: Mapping) -> Result<(Self, Mapping), serde_yaml::Error> {
        let mut common = Mapping::new();
        for key in COMMON_KEYS {
            if let Some((key, value)) = entry.remove_entry(key) {
                common.insert(key, value);
            }
        }
        Ok((
            serde_yaml::from_value(serde_yaml::Value::Mapping(common))?,
            entry,
        ))
    }

    /// Deserialize one flat rule entry: common keys through [`CommonSettings`], the rest through `body`.
    pub(crate) fn decode_entry<'de, D: Deserializer<'de>, T>(
        deserializer: D,
        body: fn(serde_yaml::Value) -> Result<T, serde_yaml::Error>,
    ) -> Result<(Self, T), D::Error> {
        let (common, rest) =
            Self::split(Mapping::deserialize(deserializer)?).map_err(D::Error::custom)?;
        let body = body(serde_yaml::Value::Mapping(rest)).map_err(D::Error::custom)?;
        Ok((common, body))
    }
}

/// Value of one rule option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum OptionValue {
    Count(usize),
    Names(Vec<String>),
}

/// One `settings:` entry: common overrides, option values, and the declaring lint file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(remote = "Self")]
#[schemars(rename = "RuleOverride")]
pub struct RuleOverride {
    #[serde(flatten, skip_deserializing)]
    pub common: CommonSettings,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, OptionValue>,
    /// Repository-declared `fail` / `pass` / `skip` examples evaluated by `acdd lint eval`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<RuleExamples>,
    pub source: String,
}

impl Serialize for RuleOverride {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for RuleOverride {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (common, over) = CommonSettings::decode_entry(deserializer, Self::deserialize)?;
        Ok(Self { common, ..over })
    }
}

/// One effective setting value and the lint file that overrides it (`None` = declared default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EffectiveSetting {
    pub name: String,
    pub value: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Declared defaults merged with the repository override of one built-in rule.
#[derive(Debug, Clone, Copy)]
pub struct ResolvedRule<'a> {
    pub decl: &'static RuleDecl,
    over: Option<&'a RuleOverride>,
}

impl<'a> ResolvedRule<'a> {
    pub fn enabled(&self) -> bool {
        self.over
            .and_then(|o| o.common.enabled)
            .unwrap_or(self.decl.enabled)
    }

    pub fn severity(&self) -> LintSeverity {
        self.over
            .and_then(|o| o.common.severity)
            .unwrap_or(self.decl.severity)
    }

    pub fn invariant(&self) -> Option<&'a str> {
        self.over
            .and_then(|o| o.common.invariant.as_deref())
            .or(self.decl.invariant)
    }

    /// Effective value of a count option (`None` when optional and unset).
    pub fn count(&self, name: RuleOption) -> Option<usize> {
        match self.over.and_then(|o| o.options.get(name.as_str())) {
            Some(OptionValue::Count(n)) => Some(*n),
            _ => match self.decl.options.iter().find(|opt| opt.name == name)?.kind {
                OptionKind::Count(default) | OptionKind::Percent(default) => Some(default),
                _ => None,
            },
        }
    }

    /// Effective value of a count option; an option that is neither configured nor defaulted is unbounded.
    pub fn limit(&self, name: RuleOption) -> usize {
        self.count(name).unwrap_or(usize::MAX)
    }

    /// Repository-declared examples of this rule.
    pub fn examples(&self) -> Option<&'a RuleExamples> {
        self.over.and_then(|o| o.examples.as_ref())
    }

    /// Configured name-list option (empty when unset).
    pub fn names(&self, name: RuleOption) -> &'a [String] {
        match self.over.and_then(|o| o.options.get(name.as_str())) {
            Some(OptionValue::Names(names)) => names,
            _ => &[],
        }
    }

    /// Lint file that explicitly sets `enabled` for this rule (`None` = declared default).
    pub fn enabled_source(&self) -> Option<&'a str> {
        self.over
            .filter(|o| o.common.enabled.is_some())
            .map(|o| o.source.as_str())
    }

    /// Effective enabled state, severity, invariant, and option values with their override sources.
    pub fn effective(&self) -> Vec<EffectiveSetting> {
        let src = |overridden: bool| {
            overridden
                .then(|| self.over.map(|o| o.source.clone()))
                .flatten()
        };
        let common = self.over.map(|o| &o.common);
        let mut out = vec![
            EffectiveSetting {
                name: "enabled".to_owned(),
                value: json!(self.enabled()),
                source: self.enabled_source().map(str::to_owned),
            },
            EffectiveSetting {
                name: "severity".to_owned(),
                value: json!(self.severity()),
                source: src(common.is_some_and(|c| c.severity.is_some())),
            },
        ];
        if let Some(inv) = self.invariant() {
            out.push(EffectiveSetting {
                name: "invariant".to_owned(),
                value: json!(inv),
                source: src(common.is_some_and(|c| c.invariant.is_some())),
            });
        }
        for opt in self.decl.options {
            let value = match opt.kind {
                OptionKind::Names | OptionKind::Zones => Some(json!(self.names(opt.name))),
                _ => self.count(opt.name).map(|n| json!(n)),
            };
            if let Some(value) = value {
                out.push(EffectiveSetting {
                    name: opt.name.as_str().to_owned(),
                    value,
                    source: src(self
                        .over
                        .is_some_and(|o| o.options.contains_key(opt.name.as_str()))),
                });
            }
        }
        out
    }

    fn validate(&self) -> Result<(), AcddError> {
        let (id, source) = (self.decl.id, self.over.map_or("", |o| o.source.as_str()));
        if self.enabled() {
            if let Some(opt) = self
                .decl
                .options
                .iter()
                .find(|o| o.kind == OptionKind::CountRequired && self.count(o.name).is_none())
            {
                return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings '{id}' in '{source}': option '{}' is required when the rule is enabled", opt.name)));
            }
        }
        for &(upper, floor) in self.decl.at_least {
            if let (Some(u), Some(f)) = (self.count(upper), self.count(floor)) {
                if u < f {
                    return Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings '{id}' in '{source}': option '{upper}' ({u}) must be >= '{floor}' ({f})")));
                }
            }
        }
        Ok(())
    }
}

const COMMON_KEYS: [&str; 3] = ["enabled", "severity", "invariant"];

impl RuleDecl {
    /// Resolve the declared option `name` of a `settings:` entry, or fail listing the valid keys.
    fn require_option(&self, name: &str, ctx: &str) -> Result<&'static OptionDecl, AcddError> {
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

/// Decode one lint file's `settings:` mapping into overrides keyed by built-in rule id.
///
/// Decoding only; [`RuleSettings::validate`] is the single validator of ids, options, types, and bounds.
pub fn parse_settings(
    source: &str,
    raw: BTreeMap<String, Mapping>,
) -> Result<BTreeMap<String, RuleOverride>, AcddError> {
    let mut out = BTreeMap::new();
    for (id, mapping) in raw {
        let decl = BuiltinRuleId::resolve(&id)?.decl();
        let ctx = format!("settings.{id} in '{source}'");
        let (common, mut rest) = CommonSettings::split(mapping).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid {ctx}: {err}"),
            )
        })?;
        let examples = rest
            .remove("examples")
            .map(serde_yaml::from_value)
            .transpose()
            .map_err(|err| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("invalid {ctx}.examples: {err}"),
                )
            })?;
        let mut options = BTreeMap::new();
        for (key, value) in rest {
            let name = key.as_str().unwrap_or_default().to_owned();
            let opt = decl.require_option(&name, &ctx)?;
            let value = serde_yaml::from_value(value).map_err(|_| {
                AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("{ctx}.{name} must be {}", opt.expected()),
                )
            })?;
            options.insert(name, value);
        }
        let source = source.to_owned();
        out.insert(
            id,
            RuleOverride {
                common,
                options,
                examples,
                source,
            },
        );
    }
    Ok(out)
}

/// Return the migration hint for a removed top-level lint key.
pub fn removed_key_hint(key: &str) -> Option<&'static str> {
    REMOVED_KEYS
        .iter()
        .find(|(removed, _)| *removed == key)
        .map(|(_, hint)| *hint)
}

/// Built-in rule overrides from `settings:` keyed by rule id; resolves declared defaults plus overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct RuleSettings(BTreeMap<String, RuleOverride>);

impl From<BTreeMap<String, RuleOverride>> for RuleSettings {
    fn from(map: BTreeMap<String, RuleOverride>) -> Self {
        Self(map)
    }
}

impl Deref for RuleSettings {
    type Target = BTreeMap<String, RuleOverride>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for RuleSettings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl RuleSettings {
    /// Resolve the declared defaults and repository override of built-in rule `id`.
    pub fn rule(&self, id: BuiltinRuleId) -> ResolvedRule<'_> {
        ResolvedRule {
            decl: id.decl(),
            over: self.0.get(id.as_str()),
        }
    }

    /// Invariant ids bound by explicit overrides of enabled built-in rules.
    pub fn override_invariants(&self) -> impl Iterator<Item = &str> + '_ {
        let enabled = self.0.iter().filter(|(id, _)| {
            id.parse::<BuiltinRuleId>()
                .is_ok_and(|id| self.rule(id).enabled())
        });
        enabled
            .filter_map(|(_, over)| over.common.invariant.as_deref().map(str::trim))
            .filter(|inv| !inv.is_empty())
    }

    /// `(rule id, option name, zone)` of every zone named by a zone-list option of an override.
    pub fn zone_refs(&self) -> impl Iterator<Item = (&str, &'static str, &str)> + '_ {
        let keyed = self
            .0
            .keys()
            .filter_map(|key| Some((key.as_str(), key.parse::<BuiltinRuleId>().ok()?)));
        keyed.flat_map(move |(key, id)| {
            let options = id.decl().options.iter();
            let zones = options.filter(|opt| opt.kind == OptionKind::Zones);
            zones.flat_map(move |opt| {
                let names = self.rule(id).names(opt.name);
                names
                    .iter()
                    .map(move |zone| (key, opt.name.as_str(), zone.as_str()))
            })
        })
    }

    /// Check that every zone-list option names a zone of `known`, listing the declared zones otherwise.
    pub fn validate_zones(&self, known: &BTreeSet<String>) -> Result<(), AcddError> {
        let mut undeclared = self
            .zone_refs()
            .filter(|(_, _, zone)| !known.contains(*zone));
        let Some((id, option, zone)) = undeclared.next() else {
            return Ok(());
        };
        let mut declared = known
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        if declared.is_empty() {
            declared = "(none)".to_owned();
        }
        let source = &self.0[id].source;
        Err(AcddError::new(ErrorCode::WorkflowSchemaInvalid, format!("settings.{id}.{option} in '{source}' names undeclared zone '{zone}'; declared zones: {declared}")))
    }

    /// Validate every override against its declaration (ids, options, types, bounds, constraints).
    ///
    /// The single settings validator: lint file loading and the persisted adapter both end here.
    pub fn validate(&self) -> Result<(), AcddError> {
        for (id, over) in &self.0 {
            let rule_id = BuiltinRuleId::resolve(id)?;
            let decl = rule_id.decl();
            let ctx = format!("settings.{id} in '{}'", over.source);
            for (name, value) in &over.options {
                let opt = decl.require_option(name, &ctx)?;
                if !opt.accepts(value) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!("{ctx}.{name} must be {}", opt.expected()),
                    ));
                }
            }
            over.common.validate(&ctx)?;
            if let Some(examples) = &over.examples {
                examples.validate(&format!("{ctx}.examples"))?;
            }
            self.rule(rule_id).validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_declarations_are_unique_and_resolve_defaults() {
        let settings = RuleSettings::default();
        assert_eq!(BuiltinRuleId::ALL.len(), BUILTIN_RULES.len());
        let mut seen = std::collections::BTreeSet::new();
        for (index, decl) in BUILTIN_RULES.iter().enumerate() {
            assert!(seen.insert(decl.id), "duplicate built-in id {}", decl.id);
            let id = BuiltinRuleId::ALL[index];
            assert_eq!(id.decl().id, id.as_str(), "typed handle {id} out of order");
            assert_eq!(id.as_str().parse::<BuiltinRuleId>().ok(), Some(id));
            let rule = settings.rule(id);
            assert_eq!(rule.enabled(), decl.enabled);
            for opt in decl.options {
                if let OptionKind::Count(default) | OptionKind::Percent(default) = opt.kind {
                    assert_eq!(rule.limit(opt.name), default, "{}", decl.id);
                    assert!(opt.accepts(&OptionValue::Count(default)), "{}", decl.id);
                }
            }
            for &(upper, floor) in decl.at_least {
                assert!(
                    decl.options.iter().any(|o| o.name == upper)
                        && decl.options.iter().any(|o| o.name == floor)
                );
            }
        }
        assert!(RuleDecl::namespaces().all(|ns| ns.ends_with('.')));
        assert!(NON_RULE_KEYS
            .iter()
            .all(|key| RuleDecl::find(key).is_none()));
    }
}
