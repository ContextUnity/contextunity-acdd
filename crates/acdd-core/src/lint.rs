//! Pure leaf architectural, graph hygiene, and documentation lint contracts.

use crate::errors::{AcddError, ErrorCode};
use crate::path_policy::{glob_matches, is_valid_scope_glob, normalize_rel_path};
use crate::schema::{AdditionalPropertiesDef, SchemaDef};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

fn schema_invalid(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg.into())
}

macro_rules! closed_lint_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$vmeta:meta])* $variant:ident => $wire:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        $vis enum $name { $($(#[$vmeta])* #[serde(rename = $wire)] $variant),+ }

        impl $name {
            /// All closed variants of this enum in canonical declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            /// Canonical `snake_case` wire identifier.
            pub const fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $wire),+ }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }

        impl FromStr for $name {
            type Err = AcddError;
            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                match raw {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(schema_invalid(format!(
                        "unknown {} '{other}'; expected one of: {}",
                        stringify!($name),
                        Self::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")
                    ))),
                }
            }
        }
    };
}

closed_lint_enum! {
    /// Closed set of lint categories evaluated by the unified lint engine.
    pub enum LintCategory {
        Arch => "arch",
        Duplicates => "duplicates",
        DeadTails => "dead_tails",
        Cycles => "cycles",
        Syntax => "syntax",
        Docs => "docs",
    }
}

impl LintCategory {
    /// Default verification categories enabled when callers omit an explicit category filter.
    pub const DEFAULT_VERIFY: [Self; 3] = [Self::Arch, Self::Syntax, Self::Docs];
}

closed_lint_enum! {
    /// Closed diagnostic severity level ordered from lowest (`warn`) to highest (`error`).
    #[derive(Default)]
    pub enum LintSeverity {
        Warn => "warn",
        #[default]
        Error => "error",
    }
}

impl LintSeverity {
    /// Return `true` when `self` is at least as severe as `minimum`.
    pub const fn meets_threshold(self, minimum: Self) -> bool {
        (self as u8) >= (minimum as u8)
    }
}

closed_lint_enum! {
    /// Closed set of 8 language-agnostic architectural rule primitives.
    pub enum ArchRuleKind {
        ForbidDependency => "forbid_dependency",
        AllowOnlyDependencies => "allow_only_dependencies",
        SingleOwner => "single_owner",
        ForbidCycles => "forbid_cycles",
        BoundaryEntry => "boundary_entry",
        MustImplement => "must_implement",
        DocIntegrity => "doc_integrity",
        AstPattern => "ast_pattern",
        Builtin => "builtin",
    }
}

closed_lint_enum! {
    /// Closed graph edge kind selector matching `crates/acdd-index` `EdgeKind` wire names.
    pub enum LintEdgeKind {
        Calls => "calls",
        PossibleCalls => "possible_calls",
        Imports => "imports",
        Contains => "contains",
        References => "references",
        Inherits => "inherits",
        Implements => "implements",
        Bases => "bases",
        Decorates => "decorates",
        Handles => "handles",
        Mutates => "mutates",
        Registers => "registers",
        Governs => "governs",
        Documents => "documents",
        ReferencesDoc => "references_doc",
        Overrides => "overrides",
        Extends => "extends",
    }
}

closed_lint_enum! {
    /// Closed edge confidence selector matching `crates/acdd-index` `EdgeConfidence` wire names.
    pub enum LintEdgeConfidence {
        Exact => "exact",
        Inferred => "inferred",
        Possible => "possible",
        Heuristic => "heuristic",
    }
}

/// Language-agnostic selector matching zones, path globs, symbols, external prefixes, decorators, or languages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoneSelector {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_symbols: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decorators: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
}

impl ZoneSelector {
    /// Return `true` when no positive selector criteria are configured.
    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
            && self.paths.is_empty()
            && self.symbols.is_empty()
            && self.external_symbols.is_empty()
            && self.decorators.is_empty()
            && self.languages.is_empty()
    }

    /// Return `true` when this selector constrains files via `zones` or `paths`.
    pub fn has_path_scope(&self) -> bool {
        !self.zones.is_empty() || !self.paths.is_empty()
    }

    /// Return `true` when `rel_path` is invalid or matches any glob in `exclude_paths`.
    pub fn is_excluded(&self, rel_path: &str) -> bool {
        let Some(norm) = normalize_rel_path(rel_path) else {
            return true;
        };
        self.exclude_paths
            .iter()
            .any(|pat| glob_matches(pat, &norm))
    }

    /// Return `true` when `rel_path` matches a `paths` or referenced `zones` glob and is not excluded.
    pub fn matches_path(&self, rel_path: &str, zones: &BTreeMap<String, Vec<String>>) -> bool {
        let Some(norm) = normalize_rel_path(rel_path) else {
            return false;
        };
        if self
            .exclude_paths
            .iter()
            .any(|pat| glob_matches(pat, &norm))
        {
            return false;
        }
        if self.paths.iter().any(|pat| glob_matches(pat, &norm)) {
            return true;
        }
        self.zones.iter().any(|zone_name| {
            zones
                .get(zone_name)
                .is_some_and(|globs| globs.iter().any(|pat| glob_matches(pat, &norm)))
        })
    }

    /// Validate all selector fields, glob syntax, and optional zone references against `known_zones`.
    pub fn validate(
        &self,
        known_zones: Option<&BTreeSet<String>>,
        ctx: &str,
    ) -> Result<(), AcddError> {
        if self.is_empty() {
            return Err(schema_invalid(format!("{ctx} selector must not be empty")));
        }
        validate_zone_refs(&self.zones, known_zones, &format!("{ctx}.zones"))?;
        validate_scope_globs(&self.paths, &format!("{ctx}.paths"))?;
        validate_scope_globs(&self.exclude_paths, &format!("{ctx}.exclude_paths"))?;
        validate_non_empty_strings(&self.symbols, &format!("{ctx}.symbols"))?;
        validate_non_empty_strings(&self.external_symbols, &format!("{ctx}.external_symbols"))?;
        validate_non_empty_strings(&self.decorators, &format!("{ctx}.decorators"))?;
        validate_non_empty_strings(&self.languages, &format!("{ctx}.languages"))?;
        Ok(())
    }
}

/// Executable architectural rule specification parsed from `acdd.yaml` or fenced `acdd-rule` blocks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchRuleSpec {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    #[serde(default)]
    pub severity: LintSeverity,
    pub kind: ArchRuleKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<ZoneSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<ZoneSelector>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owner_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entrypoints: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edge_kinds: Vec<LintEdgeKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confidences: Vec<LintEdgeConfidence>,
    #[serde(default)]
    pub include_tests: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ast_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<RuleExamples>,
}

/// Single virtual file inside a [`RuleExampleFixture`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleExampleFile {
    pub path: String,
    pub code: String,
}

/// Expected fail/pass/skip fixture for evaluating an [`ArchRuleSpec`] in memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleExampleFixture {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<RuleExampleFile>,
}

impl RuleExampleFixture {
    /// Resolve either single-file (`path` + `code`) or multi-file (`files`) fixture entries.
    pub fn resolved_files(&self) -> Vec<(&str, &str)> {
        if let (Some(path), Some(code)) = (self.path.as_deref(), self.code.as_deref()) {
            vec![(path, code)]
        } else {
            self.files
                .iter()
                .map(|f| (f.path.as_str(), f.code.as_str()))
                .collect()
        }
    }

    fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        if self.name.as_deref().is_some_and(|n| n.trim().is_empty()) {
            return Err(schema_invalid(format!("{ctx}.name must not be empty")));
        }
        let has_single = self.path.is_some() || self.code.is_some();
        let has_multi = !self.files.is_empty();
        if has_single && has_multi {
            return Err(schema_invalid(format!(
                "{ctx} must specify either (path, code) or files, not both"
            )));
        }
        if !has_single && !has_multi {
            return Err(schema_invalid(format!(
                "{ctx} must specify (path, code) or non-empty files"
            )));
        }
        if has_single && (self.path.is_none() || self.code.is_none()) {
            return Err(schema_invalid(format!(
                "{ctx} must specify both 'path' and 'code'"
            )));
        }
        let mut seen = BTreeSet::new();
        for (idx, (raw_path, code)) in self.resolved_files().into_iter().enumerate() {
            let Some(norm) = normalize_rel_path(raw_path) else {
                return Err(schema_invalid(format!(
                    "{ctx} file[{idx}] has invalid workspace-relative path '{raw_path}'"
                )));
            };
            if code.trim().is_empty() {
                return Err(schema_invalid(format!(
                    "{ctx} file[{idx}] ('{norm}') code must not be empty"
                )));
            }
            if !seen.insert(norm.clone()) {
                return Err(schema_invalid(format!(
                    "{ctx} contains duplicate file path '{norm}'"
                )));
            }
        }
        Ok(())
    }
}

/// Per-rule fail/pass/skip example fixtures evaluated by `acdd lint eval`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleExamples {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fail: Vec<RuleExampleFixture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pass: Vec<RuleExampleFixture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skip: Vec<RuleExampleFixture>,
}

impl RuleExamples {
    /// Return `true` when no `fail`, `pass`, or `skip` fixtures are configured.
    pub fn is_empty(&self) -> bool {
        self.fail.is_empty() && self.pass.is_empty() && self.skip.is_empty()
    }

    fn validate(&self, ctx: &str) -> Result<(), AcddError> {
        if self.is_empty() {
            return Err(schema_invalid(format!(
                "{ctx} must contain at least one fail, pass, or skip fixture"
            )));
        }
        for (bucket, list) in [
            ("fail", &self.fail),
            ("pass", &self.pass),
            ("skip", &self.skip),
        ] {
            for (idx, fixture) in list.iter().enumerate() {
                fixture.validate(&format!("{ctx}.{bucket}[{idx}]"))?;
            }
        }
        Ok(())
    }
}

impl ArchRuleSpec {
    /// Validate rule fields, selector non-emptiness, glob syntax, and optional zone references.
    pub fn validate(&self, known_zones: Option<&BTreeSet<String>>) -> Result<(), AcddError> {
        if self.id.trim().is_empty() {
            return Err(schema_invalid("arch rule 'id' must not be empty"));
        }
        let rule_ctx = format!("rule '{}'", self.id);
        for (field, opt) in [
            ("invariant", &self.invariant),
            ("message", &self.message),
            ("fix", &self.fix),
        ] {
            if opt.as_deref().is_some_and(|v| v.trim().is_empty()) {
                return Err(schema_invalid(format!(
                    "{rule_ctx}.{field} must not be empty when specified"
                )));
            }
        }
        if let Some(examples) = &self.examples {
            examples.validate(&format!("{rule_ctx}.examples"))?;
        }
        if let Some(from) = &self.from {
            from.validate(known_zones, &format!("{rule_ctx}.from"))?;
        }
        if let Some(to) = &self.to {
            to.validate(known_zones, &format!("{rule_ctx}.to"))?;
        }
        validate_scope_globs(&self.owner_paths, &format!("{rule_ctx}.owner_paths"))?;
        validate_scope_globs(&self.entrypoints, &format!("{rule_ctx}.entrypoints"))?;
        validate_zone_refs(&self.zones, known_zones, &format!("{rule_ctx}.zones"))?;
        if self.depth == Some(0) {
            return Err(schema_invalid(format!(
                "{rule_ctx}.depth must be at least 1"
            )));
        }
        match self.kind {
            ArchRuleKind::ForbidDependency
            | ArchRuleKind::AllowOnlyDependencies
            | ArchRuleKind::MustImplement => {
                if self.from.is_none() || self.to.is_none() {
                    return Err(schema_invalid(format!(
                        "{rule_ctx} ({}) requires both 'from' and 'to' selectors",
                        self.kind
                    )));
                }
            }
            ArchRuleKind::SingleOwner => {
                if self.owner_paths.is_empty() || self.to.is_none() {
                    return Err(schema_invalid(format!("{rule_ctx} (single_owner) requires non-empty 'owner_paths' and 'to' selector")));
                }
            }
            ArchRuleKind::BoundaryEntry => {
                if self.to.is_none() || self.entrypoints.is_empty() {
                    return Err(schema_invalid(format!("{rule_ctx} (boundary_entry) requires 'to' selector and non-empty 'entrypoints'")));
                }
            }
            ArchRuleKind::AstPattern => {
                if self.from.is_none()
                    || self
                        .ast_pattern
                        .as_deref()
                        .is_none_or(|p| p.trim().is_empty())
                {
                    return Err(schema_invalid(format!("{rule_ctx} (ast_pattern) requires 'from' selector and non-empty 'ast_pattern'")));
                }
            }
            ArchRuleKind::ForbidCycles | ArchRuleKind::DocIntegrity | ArchRuleKind::Builtin => {}
        }
        Ok(())
    }
}

/// Default per-function cognitive complexity ratchet threshold (`syntax.cognitive_complexity_exceeded`).
pub const DEFAULT_COGNITIVE_COMPLEXITY_LIMIT: usize = 20;

/// Syntax invariant settings evaluated under `LintCategory::Syntax` (`syntax.fact_budget_exceeded`, `syntax.intra_crate_type_homonym`, `syntax.file_prod_lines_exceeded`, and `syntax.cognitive_complexity_exceeded`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ComplexityLimits {
    /// Diagnostic severity emitted for syntax invariant violations (such as `syntax.fact_budget_exceeded`).
    pub severity: LintSeverity,
    /// Optional invariant ID bound to syntax checks in `enforced_invariant_ids`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    /// Optional rule IDs (full or short suffix) disabled from syntax evaluation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_rules: Vec<String>,
    /// Optional maximum non-test production end line per file (`syntax.file_prod_lines_exceeded`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_file_prod_lines: Option<usize>,
    /// Optional hard-error Git-baseline ratchet ceiling for production end line per file (`syntax.file_prod_lines_exceeded`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_file_prod_lines_error: Option<usize>,
    /// Optional maximum callable cognitive complexity (`syntax.cognitive_complexity_exceeded`; defaults to 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cognitive_complexity: Option<usize>,
}

impl Default for ComplexityLimits {
    fn default() -> Self {
        Self {
            severity: LintSeverity::Warn,
            invariant: None,
            disabled_rules: Vec::new(),
            max_file_prod_lines: None,
            max_file_prod_lines_error: None,
            max_cognitive_complexity: None,
        }
    }
}

impl ComplexityLimits {
    /// Return `true` when every field matches [`ComplexityLimits::default`].
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Return `true` when `syntax.cognitive_complexity_exceeded` is enabled under this configuration.
    pub fn is_cognitive_complexity_enabled(&self) -> bool {
        !self.disabled_rules.iter().any(|d| {
            let trimmed = d.trim();
            trimmed == "syntax.cognitive_complexity_exceeded"
                || trimmed == "cognitive_complexity_exceeded"
                || trimmed == "cognitive-complexity-exceeded"
        })
    }

    /// Validate that any complexity invariant binding is non-empty and numeric thresholds are positive.
    pub fn validate(&self) -> Result<(), AcddError> {
        if self
            .invariant
            .as_deref()
            .is_some_and(|v| v.trim().is_empty())
        {
            return Err(schema_invalid(
                "architecture.complexity.invariant must not be empty when specified",
            ));
        }
        validate_non_empty_strings(
            &self.disabled_rules,
            "architecture.complexity.disabled_rules",
        )?;
        if self.max_file_prod_lines == Some(0) {
            return Err(schema_invalid(
                "architecture.complexity.max_file_prod_lines must be >= 1 when specified",
            ));
        }
        if self.max_file_prod_lines_error == Some(0) {
            return Err(schema_invalid(
                "architecture.complexity.max_file_prod_lines_error must be >= 1 when specified",
            ));
        }
        if let (Some(warn), Some(err)) = (self.max_file_prod_lines, self.max_file_prod_lines_error)
        {
            if err < warn {
                return Err(schema_invalid(
                    "architecture.complexity.max_file_prod_lines_error must be >= max_file_prod_lines",
                ));
            }
        }
        if self.max_cognitive_complexity == Some(0) {
            return Err(schema_invalid(
                "architecture.complexity.max_cognitive_complexity must be >= 1 when specified",
            ));
        }
        Ok(())
    }
}

/// Built-in design-depth lint thresholds and overrides evaluated under `LintCategory::Arch`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DesignDepthConfig {
    /// Enable built-in design-depth lint rules (`true` by default).
    pub enabled: bool,
    /// Diagnostic severity emitted for design-depth violations (`warn` by default).
    pub severity: LintSeverity,
    /// Optional invariant ID bound to design-depth checks in `enforced_invariant_ids`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invariant: Option<String>,
    /// Optional rule IDs (full or short suffix) disabled from design-depth evaluation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_rules: Vec<String>,
    /// Maximum symbol count in a single-module SCC before `arch.design_depth.tangle` triggers (default `7`).
    pub tangle_max_members: usize,
    /// Minimum externally called functions before `arch.design_depth.shallow_module` checks depth (default `7`).
    pub shallow_module_min_external_fns: usize,
    /// Maximum source files and subdirectories in one directory before `arch.design_depth.wide_directory` triggers (default `15`).
    pub wide_directory_max_entries: usize,
    /// Enable `arch.design_depth.field_leak` for cross-type `mutates` edges (`true` by default).
    pub field_leak_enabled: bool,
    /// Optional owner type names, qualnames, IDs, or path prefixes guarded by `field_leak` (empty = all non-test types).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_leak_guarded_types: Vec<String>,
    /// Maximum line span for a single-call forwarding function before `arch.design_depth.pass_through` triggers (default `5`).
    pub pass_through_max_lines: usize,
}

impl Default for DesignDepthConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            severity: LintSeverity::Warn,
            invariant: None,
            disabled_rules: Vec::new(),
            tangle_max_members: 7,
            shallow_module_min_external_fns: 7,
            wide_directory_max_entries: 15,
            field_leak_enabled: true,
            field_leak_guarded_types: Vec::new(),
            pass_through_max_lines: 5,
        }
    }
}

impl DesignDepthConfig {
    /// Return `true` when every field matches [`DesignDepthConfig::default`].
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Return `true` when `rule_id` is active under this configuration.
    pub fn is_rule_enabled(&self, rule_id: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if rule_id == "arch.design_depth.field_leak" && !self.field_leak_enabled {
            return false;
        }
        let short = rule_id.strip_prefix("arch.design_depth.");
        !self.disabled_rules.iter().any(|d| {
            let trimmed = d.trim();
            trimmed == rule_id
                || short.is_some_and(|s| trimmed == s || trimmed == s.replace('_', "-"))
        })
    }

    /// Validate that thresholds are positive and string bindings are non-empty.
    pub fn validate(&self) -> Result<(), AcddError> {
        if self
            .invariant
            .as_deref()
            .is_some_and(|v| v.trim().is_empty())
        {
            return Err(schema_invalid(
                "architecture.design_depth.invariant must not be empty when specified",
            ));
        }
        if self.disabled_rules.iter().any(|r| r.trim().is_empty()) {
            return Err(schema_invalid(
                "architecture.design_depth.disabled_rules entries must not be empty",
            ));
        }
        if self.tangle_max_members == 0 {
            return Err(schema_invalid(
                "architecture.design_depth.tangle_max_members must be >= 1",
            ));
        }
        if self.shallow_module_min_external_fns == 0 {
            return Err(schema_invalid(
                "architecture.design_depth.shallow_module_min_external_fns must be >= 1",
            ));
        }
        if self.wide_directory_max_entries == 0 {
            return Err(schema_invalid(
                "architecture.design_depth.wide_directory_max_entries must be >= 1",
            ));
        }
        if self.pass_through_max_lines == 0 {
            return Err(schema_invalid(
                "architecture.design_depth.pass_through_max_lines must be >= 1",
            ));
        }
        Ok(())
    }
}

/// Loaded lint configuration merged from `.acdd/lint/*.yaml` (configured via `lint_dirs:`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchitectureConfig {
    /// Named architectural zones mapped to workspace-relative path globs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub zones: BTreeMap<String, Vec<String>>,
    /// Static architectural rules declared in `.acdd/lint/*.yaml`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<ArchRuleSpec>,
    /// Structural complexity thresholds evaluated under `LintCategory::Syntax`.
    #[serde(default, skip_serializing_if = "ComplexityLimits::is_default")]
    pub complexity: ComplexityLimits,
    /// Opt-in flag enabling `dead_tails.unused_public_api` checks (disabled by default for libraries).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unused_public_api: bool,
    /// Built-in design-depth thresholds and overrides evaluated under `LintCategory::Arch`.
    #[serde(default, skip_serializing_if = "DesignDepthConfig::is_default")]
    pub design_depth: DesignDepthConfig,
    /// Optional embedded universal rule IDs disabled at the repository level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_rules: Vec<String>,
}

impl ArchitectureConfig {
    /// Return `true` when no zones, rules, custom complexity thresholds, or opt-in flags are configured.
    pub fn is_empty(&self) -> bool {
        self.zones.is_empty()
            && self.rules.is_empty()
            && self.complexity.is_default()
            && !self.unused_public_api
            && self.design_depth.is_default()
            && self.disabled_rules.is_empty()
    }

    /// Return `true` when an embedded universal rule `rule_id` is enabled under this configuration.
    pub fn is_builtin_rule_enabled(&self, rule_id: &str) -> bool {
        if self.disabled_rules.iter().any(|d| d.trim() == rule_id) {
            return false;
        }
        if rule_id.starts_with("arch.design_depth.") {
            return self.design_depth.is_rule_enabled(rule_id);
        }
        if rule_id == "syntax.cognitive_complexity_exceeded" {
            return self.complexity.is_cognitive_complexity_enabled();
        }
        true
    }

    /// Return the deterministic set of declared zone names.
    pub fn zone_names(&self) -> BTreeSet<String> {
        self.zones.keys().cloned().collect()
    }

    /// Validate all declared zones, glob patterns, complexity limits, rule ID uniqueness, and zone references.
    pub fn validate(&self) -> Result<(), AcddError> {
        self.complexity.validate()?;
        self.design_depth.validate()?;
        validate_non_empty_strings(&self.disabled_rules, "architecture.disabled_rules")?;
        for (zone_name, globs) in &self.zones {
            if zone_name.trim().is_empty() {
                return Err(schema_invalid("architecture.zones name must not be empty"));
            }
            if globs.is_empty() {
                return Err(schema_invalid(format!(
                    "architecture.zones.{zone_name} must contain at least one glob pattern"
                )));
            }
            validate_scope_globs(globs, &format!("architecture.zones.{zone_name}"))?;
        }
        let known_zones = self.zone_names();
        let mut seen_ids = BTreeSet::new();
        for rule in &self.rules {
            if !seen_ids.insert(rule.id.as_str()) {
                return Err(schema_invalid(format!(
                    "duplicate architecture.rules id '{}'",
                    rule.id
                )));
            }
            rule.validate(Some(&known_zones))?;
        }
        Ok(())
    }
}

fn normalize_external_symbol_segments(symbol: &str) -> Vec<&str> {
    symbol
        .trim()
        .split([':', '.', '/'])
        .filter(|seg| !seg.is_empty())
        .collect()
}

/// Return `true` when `symbol` matches `prefix` on normalized `::`, `.`, `/`, and `:` segment boundaries.
pub fn external_symbol_matches_prefix(symbol: &str, prefix: &str) -> bool {
    let pre = normalize_external_symbol_segments(prefix);
    if pre.is_empty() {
        return false;
    }
    let sym = normalize_external_symbol_segments(symbol);
    sym.len() >= pre.len() && sym[..pre.len()] == pre[..]
}

/// Default workspace-relative path to the operator-regenerated lint allow baseline.
pub const DEFAULT_LINT_ALLOW_PATH: &str = ".acdd/lint/allow.yaml";
/// Filename excluded from `load_lint_architecture` rule merging inside `lint_dirs`.
pub const LINT_ALLOW_FILE_NAME: &str = "allow.yaml";

const fn default_allow_version() -> u32 {
    LintAllowFile::VERSION
}

/// Line-independent stable key for a single accepted lint finding in `.acdd/lint/allow.yaml`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct LintAllowEntry {
    pub rule_id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

impl LintAllowEntry {
    /// Construct a normalized allow-baseline entry excluding line numbers.
    pub fn from_parts(
        rule_id: &str,
        path: &str,
        symbol: Option<&str>,
        target: Option<&str>,
    ) -> Self {
        let trim_opt = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let p = path.trim();
        Self {
            rule_id: rule_id.trim().to_owned(),
            path: normalize_rel_path(p).unwrap_or_else(|| p.to_owned()),
            symbol: trim_opt(symbol),
            target: trim_opt(target),
        }
    }

    /// Validate entry fields fail-closed.
    pub fn validate(&self) -> Result<(), AcddError> {
        if self.rule_id.trim().is_empty() {
            return Err(schema_invalid(
                "lint allow entry 'rule_id' must not be empty",
            ));
        }
        if normalize_rel_path(&self.path).is_none() {
            return Err(schema_invalid(format!(
                "lint allow entry 'path' must be normalized relative, got '{}'",
                self.path
            )));
        }
        if self.symbol.as_deref().is_some_and(|s| s.trim().is_empty())
            || self.target.as_deref().is_some_and(|s| s.trim().is_empty())
        {
            return Err(schema_invalid(
                "lint allow entry 'symbol'/'target' must not be empty",
            ));
        }
        Ok(())
    }
}

/// Operator-regenerated baseline of accepted lint findings (`.acdd/lint/allow.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintAllowFile {
    #[serde(default = "default_allow_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<LintAllowEntry>,
}

impl Default for LintAllowFile {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            entries: Vec::new(),
        }
    }
}

impl LintAllowFile {
    const VERSION: u32 = 1;

    /// Construct a normalized, deterministically sorted allow baseline from raw entries.
    pub fn from_entries(mut entries: Vec<LintAllowEntry>) -> Self {
        for e in &mut entries {
            *e = LintAllowEntry::from_parts(
                &e.rule_id,
                &e.path,
                e.symbol.as_deref(),
                e.target.as_deref(),
            );
        }
        entries.sort();
        entries.dedup();
        Self {
            version: Self::VERSION,
            entries,
        }
    }

    /// Parse and strictly validate a YAML allow-baseline payload.
    pub fn parse_yaml(yaml: &str) -> Result<Self, AcddError> {
        let parsed: Self = serde_yaml::from_str(yaml)
            .map_err(|err| schema_invalid(format!("invalid lint allow file: {err}")))?;
        parsed.validate()?;
        Ok(Self::from_entries(parsed.entries))
    }

    /// Validate schema version and every entry fail-closed.
    pub fn validate(&self) -> Result<(), AcddError> {
        if self.version != Self::VERSION {
            return Err(schema_invalid(format!(
                "unsupported lint allow file version {}; expected {}",
                self.version,
                Self::VERSION
            )));
        }
        self.entries.iter().try_for_each(LintAllowEntry::validate)
    }

    /// Serialize to deterministic YAML after normalizing and sorting entries.
    pub fn to_yaml(&self) -> Result<String, AcddError> {
        self.validate()?;
        serde_yaml::to_string(&Self::from_entries(self.entries.clone()))
            .map_err(|err| schema_invalid(format!("failed to serialize lint allow file: {err}")))
    }
}

fn seg_norm_eq(a: &str, b: &str) -> bool {
    a == b
        || (a.contains(['-', '_'])
            && b.contains(['-', '_'])
            && a.replace('-', "_") == b.replace('-', "_"))
}

fn segs_eq(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| seg_norm_eq(x, y))
}

/// Parse valid, non-wildcard blueprint `outgoing_seams` contract refs into path segments.
pub fn parse_deferred_seams(raw_seams: &[String]) -> Vec<Vec<&str>> {
    raw_seams
        .iter()
        .filter_map(|raw| {
            let t = raw.trim();
            if t.is_empty() || t.contains(|c: char| c.is_whitespace() || "*?{}()/\\".contains(c)) {
                return None;
            }
            let segs: Vec<&str> = t.split("::").flat_map(|p| p.split('.')).collect();
            let bad = segs.len() < 2
                || segs.iter().any(|s| {
                    s.is_empty()
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                })
                || segs.iter().all(|s| {
                    matches!(
                        *s,
                        "crate" | "crates" | "src" | "lib" | "mod" | "self" | "super" | "main"
                    )
                });
            (!bad).then_some(segs)
        })
        .collect()
}

/// Match an indexed symbol/export qualname against a parsed `outgoing_seams` segment slice.
pub fn qualname_matches_seam(qn: &str, pkg_ident: Option<&str>, seam: &[&str]) -> bool {
    let nsegs: Vec<&str> = qn.split('.').filter(|s| !s.is_empty()).collect();
    if nsegs.is_empty() || seam.is_empty() {
        return false;
    }
    if segs_eq(seam, &nsegs) {
        return true;
    }
    let after_src = nsegs
        .iter()
        .position(|&s| s == "src")
        .map(|i| &nsegs[i + 1..]);
    let after_lib = after_src
        .and_then(|r| {
            r.first()
                .filter(|&&s| matches!(s, "lib" | "main"))
                .map(|_| &r[1..])
        })
        .or_else(|| {
            nsegs
                .first()
                .filter(|&&s| matches!(s, "lib" | "main"))
                .map(|_| &nsegs[1..])
        });
    let local = |r: &[&str]| {
        !r.is_empty()
            && (after_src.is_some_and(|s| segs_eq(r, s))
                || after_lib.is_some_and(|s| segs_eq(r, s)))
    };
    if seam[0] == "crate" {
        return local(&seam[1..]);
    }
    let cdir = (nsegs.len() >= 2 && nsegs[0] == "crates").then_some(nsegs[1]);
    let cident = pkg_ident.or(cdir);
    (seam[0] == "crates"
        && seam.len() >= 3
        && cdir.is_some_and(|d| seg_norm_eq(d, seam[1]))
        && local(&seam[2..]))
        || (cident.is_some_and(|c| seg_norm_eq(c, seam[0])) && local(&seam[1..]))
        || (seam[0] != "crates" && local(seam))
}

/// Canonical `SchemaDef` for the `code.lint` gate check input parameters.
pub fn lint_check_input_schema() -> SchemaDef {
    let mut category_item = SchemaDef::string();
    category_item.enum_values = Some(
        LintCategory::ALL
            .iter()
            .map(|c| Value::String(c.as_str().to_owned()))
            .collect(),
    );
    let mut severity_schema = SchemaDef::string();
    severity_schema.enum_values = Some(
        LintSeverity::ALL
            .iter()
            .map(|s| Value::String(s.as_str().to_owned()))
            .collect(),
    );
    let mut non_empty_str = SchemaDef::string();
    non_empty_str.min_length = Some(1);

    let mut root = SchemaDef::object();
    root.properties
        .insert("categories".to_owned(), SchemaDef::array(category_item));
    root.properties
        .insert("severity".to_owned(), severity_schema);
    root.properties
        .insert("rules".to_owned(), SchemaDef::array(non_empty_str.clone()));
    root.properties.insert("target".to_owned(), non_empty_str);
    root.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
    root
}

fn validate_non_empty_strings(items: &[String], ctx: &str) -> Result<(), AcddError> {
    for item in items {
        if item.trim().is_empty() {
            return Err(schema_invalid(format!("{ctx} entries must not be empty")));
        }
    }
    Ok(())
}

fn validate_scope_globs(globs: &[String], ctx: &str) -> Result<(), AcddError> {
    for glob in globs {
        if !is_valid_scope_glob(glob) {
            return Err(schema_invalid(format!(
                "{ctx} contains invalid workspace-relative glob '{glob}'"
            )));
        }
    }
    Ok(())
}

fn validate_zone_refs(
    zones: &[String],
    known_zones: Option<&BTreeSet<String>>,
    ctx: &str,
) -> Result<(), AcddError> {
    for zone in zones {
        if zone.trim().is_empty() {
            return Err(schema_invalid(format!("{ctx} entries must not be empty")));
        }
        if known_zones.is_some_and(|known| !known.contains(zone)) {
            return Err(schema_invalid(format!(
                "{ctx} references unknown zone '{zone}'"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lint_enums_roundtrip_and_reject_unknown_values() {
        assert_eq!(LintCategory::ALL.len(), 6);
        assert_eq!(
            LintCategory::DEFAULT_VERIFY,
            [LintCategory::Arch, LintCategory::Syntax, LintCategory::Docs]
        );
        for &cat in LintCategory::ALL {
            assert_eq!(cat.to_string(), cat.as_str());
            assert_eq!(cat.as_str().parse::<LintCategory>().unwrap(), cat);
            assert_eq!(
                serde_json::from_value::<LintCategory>(json!(cat.as_str())).unwrap(),
                cat
            );
        }
        assert_eq!(
            "bogus".parse::<LintCategory>().unwrap_err().code,
            ErrorCode::WorkflowSchemaInvalid
        );

        assert_eq!(LintSeverity::default(), LintSeverity::Error);
        assert!(LintSeverity::Error.meets_threshold(LintSeverity::Warn));
        assert!(!LintSeverity::Warn.meets_threshold(LintSeverity::Error));
        for &sev in LintSeverity::ALL {
            assert_eq!(sev.as_str().parse::<LintSeverity>().unwrap(), sev);
        }
        assert_eq!(ArchRuleKind::ALL.len(), 9);
        assert_eq!(
            "builtin".parse::<ArchRuleKind>().unwrap(),
            ArchRuleKind::Builtin
        );
        for &k in ArchRuleKind::ALL {
            assert_eq!(k.as_str().parse::<ArchRuleKind>().unwrap(), k);
        }
        assert_eq!(LintEdgeKind::ALL.len(), 17);
        for &ek in LintEdgeKind::ALL {
            assert_eq!(ek.as_str().parse::<LintEdgeKind>().unwrap(), ek);
        }
        assert_eq!(LintEdgeConfidence::ALL.len(), 4);
        for &ec in LintEdgeConfidence::ALL {
            assert_eq!(ec.as_str().parse::<LintEdgeConfidence>().unwrap(), ec);
        }
    }

    #[test]
    fn arch_rule_spec_and_architecture_config_validation_matrix() {
        let valid_yaml = r#"
zones:
  core: ["crates/acdd-core/src/**"]
  index: ["crates/acdd-index/src/**"]
rules:
  - id: INV-CORE-LEAF
    invariant: INV-CORE-LEAF
    severity: error
    kind: forbid_dependency
    from: { zones: ["core"] }
    to: { zones: ["index"], external_symbols: ["rusqlite"] }
    edge_kinds: ["imports", "calls", "references"]
    confidences: ["exact", "inferred"]
  - id: INV-ALLOW-ONLY
    kind: allow_only_dependencies
    from: { paths: ["src/{cli,mcp}/**"] }
    to: { zones: ["core"] }
  - id: INV-GIT-OWNER
    kind: single_owner
    owner_paths: ["crates/acdd-core/src/git.rs"]
    to: { external_symbols: ["std::process::Command"] }
  - id: INV-NO-ZONES-CYCLE
    kind: forbid_cycles
    zones: ["core", "index"]
    depth: 2
  - id: INV-BOUNDARY
    kind: boundary_entry
    to: { zones: ["index"] }
    entrypoints: ["**/mod.rs", "**/lib.rs"]
  - id: INV-TRAIT
    kind: must_implement
    from: { paths: ["src/providers/**"], decorators: ["provider"], languages: ["python"] }
    to: { symbols: ["DomainProvider"] }
  - id: INV-DOCS
    kind: doc_integrity
    severity: warn
    from: { paths: ["docs/**"] }
  - id: INV-AST
    kind: ast_pattern
    from: { paths: ["src/**", "crates/**"], exclude_paths: ["crates/acdd-core/src/git.rs"], languages: ["rust"] }
    ast_pattern: 'Command::new("git")'
"#;
        let cfg: ArchitectureConfig = serde_yaml::from_str(valid_yaml).unwrap();
        assert!(!cfg.is_empty());
        assert_eq!(
            cfg.zone_names(),
            BTreeSet::from(["core".to_owned(), "index".to_owned()])
        );
        cfg.validate().unwrap();

        let bad_configs: &[(&str, &str)] = &[
            ("unknown_top_level_field", "zones: {}\nunknown_field: true\n"),
            ("unknown_selector_field", "rules:\n  - id: r1\n    kind: doc_integrity\n    from: { paths: [\"docs/**\"], bogus: 1 }\n"),
            ("empty_selector", "rules:\n  - id: r1\n    kind: doc_integrity\n    from: {}\n"),
            ("exclude_only_selector", "rules:\n  - id: r1\n    kind: doc_integrity\n    from: { exclude_paths: [\"docs/archive/**\"] }\n"),
            ("unknown_zone_ref", "zones:\n  core: [\"crates/acdd-core/**\"]\nrules:\n  - id: r1\n    kind: forbid_dependency\n    from: { zones: [\"missing\"] }\n    to: { zones: [\"core\"] }\n"),
            ("duplicate_rule_id", "rules:\n  - id: dup\n    kind: doc_integrity\n  - id: dup\n    kind: doc_integrity\n"),
            ("invalid_zone_glob", "zones:\n  bad: [\"../outside/**\"]\n"),
            ("empty_zone_globs", "zones:\n  empty: []\n"),
            ("forbid_dep_missing_to", "rules:\n  - id: r1\n    kind: forbid_dependency\n    from: { paths: [\"src/**\"] }\n"),
            ("single_owner_missing_owners", "rules:\n  - id: r1\n    kind: single_owner\n    to: { external_symbols: [\"rusqlite\"] }\n"),
            ("boundary_missing_entrypoints", "rules:\n  - id: r1\n    kind: boundary_entry\n    to: { paths: [\"src/**\"] }\n"),
            ("ast_pattern_missing_pattern", "rules:\n  - id: r1\n    kind: ast_pattern\n    from: { paths: [\"src/**\"] }\n"),
            ("forbid_cycles_zero_depth", "rules:\n  - id: r1\n    kind: forbid_cycles\n    depth: 0\n"),
        ];
        for &(label, yaml) in bad_configs {
            if let Ok(cfg) = serde_yaml::from_str::<ArchitectureConfig>(yaml) {
                let err = cfg
                    .validate()
                    .expect_err(&format!("{label}: expected validation failure"));
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
            }
        }
    }

    #[test]
    fn zone_selector_matches_paths_and_external_symbol_prefixes() {
        let zones = BTreeMap::from([(
            "core".to_owned(),
            vec!["crates/{acdd-core,acdd-leaf}/src/**".to_owned()],
        )]);
        let sel = ZoneSelector {
            zones: vec!["core".to_owned()],
            paths: vec!["src/shared/*.rs".to_owned()],
            exclude_paths: vec!["crates/acdd-core/src/git.rs".to_owned()],
            ..ZoneSelector::default()
        };
        assert!(sel.has_path_scope());
        assert!(sel.matches_path("crates/acdd-core/src/lib.rs", &zones));
        assert!(sel.matches_path("crates/acdd-leaf/src/mod.rs", &zones));
        assert!(sel.matches_path("src/shared/fmt.rs", &zones));
        assert!(!sel.matches_path("crates/acdd-core/src/git.rs", &zones));
        assert!(!sel.matches_path("crates/acdd-index/src/lib.rs", &zones));
        assert!(!sel.matches_path("../outside.rs", &zones));

        let ext_only = ZoneSelector {
            external_symbols: vec!["rusqlite".to_owned()],
            ..ZoneSelector::default()
        };
        assert!(!ext_only.has_path_scope());
        assert!(!ext_only.matches_path("crates/acdd-core/src/lib.rs", &zones));

        for &(sym, pre, expected) in &[
            ("rusqlite::Connection", "rusqlite", true),
            ("rusqlite.connect", "rusqlite", true),
            ("rusqlite/driver", "rusqlite", true),
            ("rusqlite:v1", "rusqlite", true),
            ("rusqlite", "rusqlite", true),
            ("rusqlite_helper", "rusqlite", false),
            ("rusqlite_helper::open", "rusqlite", false),
            ("std::process::Command::new", "std::process::Command", true),
            ("std.process.Command", "std::process::Command", true),
            ("std::process::CommandArgs", "std::process::Command", false),
            ("anything", "", false),
        ] {
            assert_eq!(
                external_symbol_matches_prefix(sym, pre),
                expected,
                "{sym:?} vs {pre:?}"
            );
        }
    }

    #[test]
    fn lint_check_input_schema_validates_contract() {
        let schema = lint_check_input_schema();
        schema.validate_schema("$").unwrap();
        let _json_schema = schemars::schema_for!(ArchitectureConfig);

        assert!(ComplexityLimits {
            max_file_prod_lines_error: Some(0),
            ..ComplexityLimits::default()
        }
        .validate()
        .is_err());
        assert!(ComplexityLimits {
            max_file_prod_lines: Some(800),
            max_file_prod_lines_error: Some(400),
            ..ComplexityLimits::default()
        }
        .validate()
        .is_err());
        assert!(ComplexityLimits {
            max_file_prod_lines: Some(800),
            max_file_prod_lines_error: Some(1200),
            ..ComplexityLimits::default()
        }
        .validate()
        .is_ok());

        for (label, val, expect_ok) in [
            ("empty", json!({}), true),
            (
                "valid",
                json!({"categories": ["arch", "docs"], "severity": "warn", "rules": ["INV-CORE-LEAF"], "target": "crates/acdd-core/src"}),
                true,
            ),
            ("bad_cat", json!({"categories": ["bogus"]}), false),
            ("bad_sev", json!({"severity": "fatal"}), false),
            ("empty_rule", json!({"rules": [""]}), false),
            ("empty_target", json!({"target": ""}), false),
            ("extra_prop", json!({"extra": true}), false),
        ] {
            assert_eq!(
                schema.validate_value(&val, "$").is_ok(),
                expect_ok,
                "{label}"
            );
        }
    }

    #[test]
    fn arch_rule_fix_and_examples_validation_matrix() {
        let valid = r#"
zones:
  core: ["crates/acdd-core/src/**"]
rules:
  - id: ARCH-EX
    kind: ast_pattern
    from: { zones: ["core"], languages: ["rust"] }
    ast_pattern: "std::fs::read_to_string($P)"
    fix: "Use acdd_core::fs::read_confined_utf8."
    examples:
      fail:
        - name: direct_read
          path: "crates/acdd-core/src/bad.rs"
          code: 'pub fn f() { let _ = std::fs::read_to_string("a"); }'
      pass:
        - files:
            - path: "crates/acdd-core/src/good.rs"
              code: 'pub fn g() -> usize { 1 }'
      skip:
        - path: "src/cli/other.rs"
          code: 'pub fn h() { let _ = std::fs::read_to_string("a"); }'
"#;
        let cfg: ArchitectureConfig = serde_yaml::from_str(valid).unwrap();
        assert!(cfg.validate().is_ok());

        let invalid_cases = [
            ("empty_fix", "fix: \"   \""),
            ("empty_examples", "examples: {}"),
            ("empty_fixture", "examples:\n      fail: [{}]"),
            ("path_without_code", "examples:\n      pass:\n        - path: \"src/a.rs\""),
            (
                "both_single_and_files",
                "examples:\n      fail:\n        - path: \"src/a.rs\"\n          code: \"fn a() {}\"\n          files:\n            - path: \"src/b.rs\"\n              code: \"fn b() {}\"",
            ),
            (
                "traversal_path",
                "examples:\n      fail:\n        - path: \"../escape.rs\"\n          code: \"fn a() {}\"",
            ),
            (
                "empty_code",
                "examples:\n      pass:\n        - path: \"src/a.rs\"\n          code: \"   \"",
            ),
            (
                "duplicate_files",
                "examples:\n      pass:\n        - files:\n            - path: \"src/a.rs\"\n              code: \"fn a() {}\"\n            - path: \"./src/a.rs\"\n              code: \"fn b() {}\"",
            ),
        ];
        for (label, snippet) in invalid_cases {
            let yaml = format!("rules:\n  - id: R1\n    kind: doc_integrity\n    {snippet}\n");
            let parsed: ArchitectureConfig = serde_yaml::from_str(&yaml).unwrap();
            let err = parsed.validate().expect_err(label);
            assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
        }
    }
}
