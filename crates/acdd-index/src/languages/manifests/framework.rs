use std::collections::BTreeMap;
use std::collections::BTreeSet;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// Validated framework rule data consumed by generic language operations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameworkManifest {
    /// Whether this effective pack may contribute rules; local false masks bundled defaults.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Framework identifier, taken from the user manifest's filename stem.
    #[serde(skip)]
    pub name: String,
    /// Selects merging explicitly when true; merging is also the default.
    #[serde(default, skip_serializing)]
    extend: bool,
    /// Selects replacement of the bundled table when true.
    #[serde(default, skip_serializing)]
    replace: bool,
    /// Members inherited from known external class hierarchies.
    #[serde(default)]
    pub class_hierarchy_receivers: Vec<ClassHierarchyReceiverRule>,
    /// Routes declared with framework decorators.
    #[serde(default)]
    pub route_decorators: Vec<RouteDecoratorRule>,
    /// Routes registered with framework calls.
    #[serde(default)]
    pub route_calls: Vec<RouteCallRule>,
    /// Provider references created by dependency-injection calls.
    #[serde(default)]
    pub di_calls: Vec<DiCallRule>,
    #[serde(default)]
    pub(crate) semantic_rules: Vec<super::SemanticRule>,
    #[serde(default)]
    pub(crate) syntax_rules: Vec<super::syntax::SyntaxRule>,
    /// Base class, interface, or protocol names whose subclasses' methods are live entrypoints.
    #[serde(default)]
    pub subclass_entrypoints: Vec<String>,
    /// Relative path prefixes or segments treated as test contexts by dead_tails.
    #[serde(default)]
    pub test_context_paths: Vec<String>,
    /// External symbols (matched on `::`, `.`, `/` segments) of filesystem, subprocess, or network I/O that `perf.no_io_in_loop` follows.
    #[serde(default)]
    pub io_sinks: Vec<String>,
    /// Decorators whose targets are data carriers (exempt from `field_leak` on direct field access).
    #[serde(default)]
    pub data_carrier_decorators: Vec<String>,
    /// Exported framework entrypoints requiring package activation.
    #[serde(default)]
    pub exported_entrypoints: Vec<ExportedEntrypointRule>,
    /// Framework test-driver bases or decorators executed by test harnesses.
    #[serde(default)]
    pub test_drivers: Vec<TestDriverRule>,
}

/// Exported framework entrypoint rule requiring package activation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportedEntrypointRule {
    /// Exported symbol or path name.
    pub name: String,
    /// Activation conditions (must include at least one package condition).
    pub activation: Vec<super::ActivationCondition>,
}

/// Framework test-driver rule declaring bases or decorators executed by test harnesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestDriverRule {
    /// Qualified base class or decorator identity.
    pub pattern: String,
}

/// External members supplied by a known base class.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassHierarchyReceiverRule {
    /// Fully qualified base identities accepted by this rule.
    pub bases: Vec<String>,
    /// Provider identity recorded for inherited members.
    #[serde(default)]
    pub provider: String,
    /// Member paths supplied by the base.
    #[serde(default)]
    pub members: Vec<String>,
    /// Finite result policies for declared complete member paths.
    #[serde(default, deserialize_with = "deserialize_returns")]
    pub returns: BTreeMap<String, ReturnPolicy>,
    /// Marks subclasses as data carriers (exempt from `field_leak` on direct field access).
    #[serde(default)]
    pub data_carrier: bool,
    /// Marks subclasses as per-file name owners (exempt from `intra_crate_type_homonym`).
    #[serde(default)]
    pub per_file_name: bool,
    /// Method names or `prefix_*` wildcards overridden on subclasses of `bases`.
    #[serde(default)]
    pub overrides: Vec<String>,
}

/// A result admitted by one effective hierarchy member rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub enum ReturnPolicy {
    /// Preserve the proven original receiver, including local subclass identity.
    #[serde(rename = "self")]
    SelfReceiver,
    /// Select a unique effective hierarchy row in the same pack.
    #[serde(rename = "receiver")]
    Receiver {
        /// One declared base identity on the target row.
        base: String,
    },
}

fn deserialize_returns<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, ReturnPolicy>, D::Error> {
    struct Returns;
    impl<'de> serde::de::Visitor<'de> for Returns {
        type Value = BTreeMap<String, ReturnPolicy>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("unique hierarchy return-policy member keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, ReturnPolicy>()? {
                if values.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom(
                        "duplicate hierarchy return-policy member",
                    ));
                }
                if values.len() > 256 {
                    return Err(serde::de::Error::custom(
                        "hierarchy returns exceed 256 entries",
                    ));
                }
            }
            Ok(values)
        }
    }
    deserializer.deserialize_map(Returns)
}

/// Route metadata extracted from a decorator call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteDecoratorRule {
    /// Callee identity. A leading dot matches a qualified member suffix.
    pub callee: String,
    /// HTTP method represented by the decorator.
    pub method: String,
    /// Zero-based positional argument containing the route path.
    pub path_argument: usize,
    /// Optional receiver basenames required for member-call decorators.
    #[serde(default)]
    pub receiver_names: Vec<String>,
    /// Whether route paths may omit a leading slash or caret.
    #[serde(default)]
    pub allow_relative_path: bool,
    /// Optional literal method-list keyword.
    #[serde(default)]
    pub methods_keyword: Option<String>,
    /// Prefix providers eligible for this route rule.
    #[serde(default)]
    pub prefixes: Vec<RoutePrefixRule>,
}

/// Finite syntax forms that contribute a route prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoutePrefixRule {
    /// A statically attached child receiver and optional literal prefix.
    Attachment {
        /// Configured qualified member suffix.
        callee: String,
        /// Child receiver argument.
        child_argument: usize,
        /// Optional prefix keyword on the attachment.
        prefix_keyword: String,
    },
    /// A constructor assigned to a lexical receiver.
    Constructor {
        /// Configured constructor identity.
        callee: String,
        /// Literal prefix keyword.
        keyword: String,
    },
    /// A literal argument on an enclosing class decorator.
    ClassDecorator {
        /// Configured decorator identity.
        callee: String,
        /// Literal positional prefix argument.
        argument: usize,
    },
}

/// Route metadata extracted from a registration call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteCallRule {
    /// Callee identity.
    pub callee: String,
    /// HTTP method represented by the registration.
    pub method: String,
    /// Zero-based positional argument containing the route path.
    pub path_argument: usize,
    /// First handler position; later positional handlers are retained as middleware.
    #[serde(default)]
    pub handler_argument: Option<usize>,
    /// Optional receiver basenames required for member-call registrations.
    #[serde(default)]
    pub receiver_names: Vec<String>,
    /// Whether route paths may omit a leading slash or caret.
    #[serde(default)]
    pub allow_relative_path: bool,
    /// Optional literal method-list keyword.
    #[serde(default)]
    pub methods_keyword: Option<String>,
    /// Optional literal route-name keyword.
    #[serde(default)]
    pub name_keyword: Option<String>,
    /// Prefix providers eligible for this route rule.
    #[serde(default)]
    pub prefixes: Vec<RoutePrefixRule>,
    /// Optional literal module include accepted in a handler position.
    #[serde(default)]
    pub include: Option<RouteIncludeRule>,
    /// Named finite receiver-registration proof required before admission.
    #[serde(default)]
    pub registration_guard: Option<String>,
}

/// Module include identity extracted from a route handler argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteIncludeRule {
    /// Exact or member-suffix callee.
    pub callee: String,
    /// Literal module argument.
    pub argument: usize,
    /// Literal namespace keyword.
    pub namespace_keyword: String,
}

/// A dependency-injection call argument that names a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiCallRule {
    /// Callee identity. A leading dot matches a qualified member suffix.
    pub callee: String,
    /// Zero-based positional argument containing the provider.
    pub argument: usize,
}

/// Typed framework rule families whose eligible identities are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleDomain {
    /// Inherited external members.
    ClassHierarchyReceivers,
    /// Dependency-injection calls.
    DiCalls,
    /// Route registration calls.
    RouteCalls,
    /// Route decorators.
    RouteDecorators,
    /// Common semantic rules.
    SemanticRules,
}

/// Canonical merge identity, independent of a rule's mutable payload.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(untagged)]
pub enum RuleIdentity {
    /// A class hierarchy rule's ordered base list.
    ClassHierarchy {
        /// Fully qualified bases in their declared order.
        bases: Vec<String>,
    },
    /// A route rule's callee and HTTP method.
    Route {
        /// Callee identity.
        callee: String,
        /// HTTP method.
        method: String,
    },
    /// A dependency-injection rule's callee.
    DependencyInjection {
        /// Callee identity.
        callee: String,
    },
    /// A semantic rule's stable identifier.
    Semantic {
        /// Manifest rule identifier.
        id: String,
    },
    /// An exported entrypoint rule's name.
    ExportedEntrypoint {
        /// Exported symbol or path name.
        name: String,
    },
    /// A test-driver rule's pattern.
    TestDriver {
        /// Qualified base class or decorator identity.
        pattern: String,
    },
}

/// Stable reason for an ephemeral framework coverage diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleCoverageCode {
    /// A project substitution removed a previously eligible bundled identity.
    EligibleRuleIdentityRemoved,
}

/// A current-inventory framework substitution diagnostic, never persisted as an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RuleCoverageDiagnostic {
    /// Framework manifest name.
    pub framework: String,
    /// Existing workspace scope, empty for the primary workspace.
    pub workspace: String,
    /// Actual inventory language.
    pub language: String,
    /// Typed rule family.
    pub rule_domain: RuleDomain,
    /// Stable diagnostic code.
    pub code: RuleCoverageCode,
    /// Canonical identities absent from the effective substitution.
    pub removed_eligible_rule_identities: Vec<RuleIdentity>,
}

impl ClassHierarchyReceiverRule {
    /// Whether this row declares any framework convention metadata beyond receiver members.
    pub(crate) fn has_conventions(&self) -> bool {
        self.data_carrier || self.per_file_name || !self.overrides.is_empty()
    }

    /// Validates new policy payload without restricting legacy member-only rows.
    pub(crate) fn validate_returns(&self, name_bytes: usize) -> Result<()> {
        anyhow::ensure!(
            self.returns.len() <= 256,
            "hierarchy returns exceed 256 entries"
        );
        let valid = |name: &str| {
            !name.trim().is_empty()
                && name.len() <= name_bytes
                && !name.chars().any(char::is_control)
        };
        for (member, policy) in &self.returns {
            anyhow::ensure!(
                valid(member) && self.members.contains(member),
                "hierarchy return key must name a declared member within name_bytes"
            );
            if let ReturnPolicy::Receiver { base } = policy {
                anyhow::ensure!(
                    valid(base) && super::syntax::ReturnTypeSpec::parse(base).is_ok(),
                    "hierarchy return base exceeds name_bytes or is malformed"
                );
            }
        }
        Ok(())
    }
    fn identity(&self) -> RuleIdentity {
        RuleIdentity::ClassHierarchy {
            bases: self.bases.clone(),
        }
    }
}

fn route_identity(callee: &str, method: &str) -> RuleIdentity {
    RuleIdentity::Route {
        callee: callee.to_owned(),
        method: method.to_owned(),
    }
}

impl RouteDecoratorRule {
    pub(crate) fn identity(&self) -> RuleIdentity {
        route_identity(&self.callee, &self.method)
    }
}

impl RouteCallRule {
    pub(crate) fn identity(&self) -> RuleIdentity {
        route_identity(&self.callee, &self.method)
    }
}

impl DiCallRule {
    pub(crate) fn identity(&self) -> RuleIdentity {
        RuleIdentity::DependencyInjection {
            callee: self.callee.clone(),
        }
    }
}

impl super::SemanticRule {
    fn identity(&self) -> RuleIdentity {
        RuleIdentity::Semantic {
            id: self.id.clone(),
        }
    }
}

fn default_enabled() -> bool {
    true
}

impl FrameworkManifest {
    pub(crate) fn rule_identities(&self, domain: RuleDomain) -> BTreeSet<RuleIdentity> {
        if !self.enabled {
            return BTreeSet::new();
        }
        match domain {
            RuleDomain::ClassHierarchyReceivers => self
                .class_hierarchy_receivers
                .iter()
                .map(ClassHierarchyReceiverRule::identity)
                .collect(),
            RuleDomain::RouteDecorators => self
                .route_decorators
                .iter()
                .map(RouteDecoratorRule::identity)
                .collect(),
            RuleDomain::RouteCalls => self
                .route_calls
                .iter()
                .map(RouteCallRule::identity)
                .collect(),
            RuleDomain::DiCalls => self.di_calls.iter().map(DiCallRule::identity).collect(),
            RuleDomain::SemanticRules => self
                .semantic_rules
                .iter()
                .map(super::SemanticRule::identity)
                .collect(),
        }
    }

    /// Merges project rules before bundled rules, unless replacement is explicit.
    pub(crate) fn with_bundled_rules(self, bundled: &Self) -> Self {
        if self.replace {
            return Self {
                extend: false,
                replace: false,
                ..self
            };
        }

        Self {
            name: self.name,
            enabled: self.enabled,
            extend: false,
            replace: false,
            class_hierarchy_receivers: merge_typed_rules(
                self.class_hierarchy_receivers,
                &bundled.class_hierarchy_receivers,
                ClassHierarchyReceiverRule::identity,
            ),
            route_decorators: merge_typed_rules(
                self.route_decorators,
                &bundled.route_decorators,
                RouteDecoratorRule::identity,
            ),
            route_calls: merge_typed_rules(
                self.route_calls,
                &bundled.route_calls,
                RouteCallRule::identity,
            ),
            semantic_rules: merge_typed_rules(
                self.semantic_rules,
                &bundled.semantic_rules,
                super::SemanticRule::identity,
            ),
            syntax_rules: {
                let mut seen = BTreeSet::new();
                self.syntax_rules
                    .into_iter()
                    .chain(bundled.syntax_rules.iter().cloned())
                    .filter(|rule| seen.insert(rule.id.clone()))
                    .collect()
            },
            di_calls: merge_typed_rules(self.di_calls, &bundled.di_calls, DiCallRule::identity),
            subclass_entrypoints: merge_unique_strings(
                self.subclass_entrypoints,
                &bundled.subclass_entrypoints,
            ),
            io_sinks: merge_unique_strings(self.io_sinks, &bundled.io_sinks),
            test_context_paths: merge_unique_strings(
                self.test_context_paths,
                &bundled.test_context_paths,
            ),
            data_carrier_decorators: merge_unique_strings(
                self.data_carrier_decorators,
                &bundled.data_carrier_decorators,
            ),
            exported_entrypoints: merge_typed_rules(
                self.exported_entrypoints,
                &bundled.exported_entrypoints,
                |rule| RuleIdentity::ExportedEntrypoint {
                    name: rule.name.clone(),
                },
            ),
            test_drivers: merge_typed_rules(self.test_drivers, &bundled.test_drivers, |rule| {
                RuleIdentity::TestDriver {
                    pattern: rule.pattern.clone(),
                }
            }),
        }
    }

    /// Checks typed rules against the shape needed by extraction.
    fn validate(&self) -> Result<()> {
        for rule in &self.class_hierarchy_receivers {
            rule.validate_returns(4096)?;
            let has_members = !rule.members.is_empty();
            anyhow::ensure!(
                !rule.bases.is_empty()
                    && rule.bases.iter().all(|base| !base.trim().is_empty())
                    && (has_members || rule.has_conventions())
                    && (!has_members || !rule.provider.trim().is_empty())
                    && rule.members.iter().all(|member| !member.trim().is_empty()),
                "class hierarchy receiver rules need bases and either members with a provider or convention fields"
            );
            for pattern in &rule.overrides {
                validate_override_pattern(pattern)?;
            }
        }
        for rule in &self.route_decorators {
            anyhow::ensure!(rule.path_argument < 32, "route path argument exceeds limit");
            validate_callee(&rule.callee)?;
            validate_method(&rule.method)?;
            validate_receiver_names(&rule.receiver_names)?;
            validate_route_metadata(rule.methods_keyword.as_deref(), &rule.prefixes)?;
        }
        for rule in &self.route_calls {
            anyhow::ensure!(
                rule.path_argument < 32
                    && rule.handler_argument.is_none_or(|argument| argument < 32),
                "route argument exceeds limit"
            );
            validate_callee(&rule.callee)?;
            validate_method(&rule.method)?;
            validate_receiver_names(&rule.receiver_names)?;
            validate_route_metadata(rule.methods_keyword.as_deref(), &rule.prefixes)?;
            if let Some(keyword) = &rule.name_keyword {
                validate_callee(keyword)?;
            }
            if let Some(include) = &rule.include {
                validate_callee(&include.callee)?;
                validate_callee(&include.namespace_keyword)?;
                anyhow::ensure!(include.argument < 32, "include argument exceeds limit");
            }
            if let Some(guard) = &rule.registration_guard {
                anyhow::ensure!(
                    self.syntax_rules
                        .iter()
                        .any(|syntax| syntax.id.as_str() == *guard
                            && matches!(
                                syntax.operation,
                                super::syntax::SyntaxOperation::ReceiverRegistration { .. }
                            )),
                    "registration_guard must name a receiver_registration rule"
                );
            }
            anyhow::ensure!(
                rule.handler_argument != Some(rule.path_argument),
                "route path and handler arguments must differ"
            );
        }
        let mut ids = BTreeSet::new();
        for rule in &self.syntax_rules {
            anyhow::ensure!(
                ids.insert(rule.id.as_str()),
                "duplicate syntax rule id {}",
                rule.id
            );
            rule.validate()?;
        }
        ids.clear();
        for rule in &self.semantic_rules {
            anyhow::ensure!(
                ids.insert(rule.id.as_str()),
                "duplicate semantic rule id {}",
                rule.id
            );
            rule.validate()?;
        }
        for rule in &self.di_calls {
            validate_callee(&rule.callee)?;
        }
        validate_string_list(&self.subclass_entrypoints, "subclass_entrypoints")?;
        validate_string_list(&self.test_context_paths, "test_context_paths")?;
        validate_string_list(&self.io_sinks, "io_sinks")?;
        validate_string_list(&self.data_carrier_decorators, "data_carrier_decorators")?;
        for rule in &self.exported_entrypoints {
            validate_callee(&rule.name)?;
            super::ActivationCondition::validate_slice(&rule.activation)?;
            anyhow::ensure!(
                activation_has_package(&rule.activation),
                "exported_entrypoints entry '{}' requires package activation",
                rule.name
            );
        }
        for rule in &self.test_drivers {
            validate_callee(&rule.pattern)?;
        }
        Ok(())
    }

    /// Parses one framework manifest according to its filename extension.
    ///
    /// TOML semantic validation is delegated to the TOML parser and YAML shape
    /// validation to serde_yaml. Unknown top-level fields remain errors.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported extensions, malformed input, invalid
    /// typed rules, or unknown sections.
    pub(crate) fn parse(name: String, extension: &str, source: &str) -> Result<Self> {
        let mut manifest = match ManifestFormat::from_extension(extension)? {
            ManifestFormat::Toml => toml::from_str::<Self>(source)
                .with_context(|| format!("invalid TOML framework manifest {name}"))?,
            ManifestFormat::Yaml => serde_yaml::from_str::<Self>(source)
                .with_context(|| format!("invalid YAML framework manifest {name}"))?,
        };
        if manifest.extend && manifest.replace {
            bail!("framework manifest cannot set both extend and replace to true");
        }
        manifest.validate()?;
        manifest.name = name;
        Ok(manifest)
    }
}

fn merge_unique_strings(local: Vec<String>, bundled: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    local
        .into_iter()
        .chain(bundled.iter().cloned())
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

fn validate_string_list(values: &[String], field: &str) -> Result<()> {
    anyhow::ensure!(values.len() <= 256, "{field} exceeds 256 entries");
    for value in values {
        anyhow::ensure!(
            !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control),
            "{field} entries must be non-empty strings within 256 bytes"
        );
    }
    Ok(())
}

fn validate_route_metadata(methods: Option<&str>, prefixes: &[RoutePrefixRule]) -> Result<()> {
    if let Some(keyword) = methods {
        validate_callee(keyword)?;
    }
    for prefix in prefixes {
        match prefix {
            RoutePrefixRule::Attachment {
                callee,
                child_argument,
                prefix_keyword,
            } => {
                validate_callee(callee)?;
                validate_callee(prefix_keyword)?;
                anyhow::ensure!(*child_argument < 32, "attachment argument exceeds limit");
            }
            RoutePrefixRule::Constructor { callee, keyword } => {
                validate_callee(callee)?;
                validate_callee(keyword)?;
            }
            RoutePrefixRule::ClassDecorator { callee, argument } => {
                validate_callee(callee)?;
                anyhow::ensure!(*argument < 32, "decorator argument exceeds limit");
            }
        }
    }
    Ok(())
}

fn merge_typed_rules<T: Clone>(
    project: Vec<T>,
    bundled: &[T],
    identity: impl Fn(&T) -> RuleIdentity,
) -> Vec<T> {
    let mut seen = BTreeSet::new();
    project
        .iter()
        .chain(bundled)
        .filter(|rule| seen.insert(identity(rule)))
        .cloned()
        .collect()
}

fn validate_override_pattern(pattern: &str) -> Result<()> {
    anyhow::ensure!(
        !pattern.trim().is_empty()
            && pattern.len() <= 256
            && !pattern.chars().any(|c| c.is_whitespace() || c.is_control()),
        "override pattern must be a non-empty identifier or prefix_* wildcard"
    );
    if let Some(prefix) = pattern.strip_suffix('*') {
        anyhow::ensure!(
            !prefix.is_empty() && !prefix.contains('*'),
            "override wildcard pattern '{pattern}' must have a non-empty prefix and a single trailing '*'"
        );
    } else {
        anyhow::ensure!(
            !pattern.contains('*'),
            "override wildcard pattern '{pattern}' may only place '*' at the end"
        );
    }
    Ok(())
}

/// Matches an exact override name or a `prefix_*` wildcard requiring at least one character after `prefix`.
pub(crate) fn override_pattern_matches(pattern: &str, member: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => member.len() > prefix.len() && member.starts_with(prefix),
        None => pattern == member,
    }
}

fn activation_has_package(conditions: &[super::ActivationCondition]) -> bool {
    !conditions.is_empty()
        && conditions.iter().all(|cond| match cond {
            super::ActivationCondition::Package { name } => !name.trim().is_empty(),
            super::ActivationCondition::Any { conditions } => activation_has_package(conditions),
            _ => false,
        })
}

fn validate_callee(callee: &str) -> Result<()> {
    anyhow::ensure!(
        !callee.trim().is_empty() && !callee.chars().any(char::is_whitespace),
        "framework rule callee must be a non-empty identifier path"
    );
    Ok(())
}

fn validate_method(method: &str) -> Result<()> {
    anyhow::ensure!(
        !method.trim().is_empty()
            && method.chars().all(|character| {
                character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
            }),
        "framework route method must be uppercase"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManifestFormat {
    Toml,
    Yaml,
}

impl ManifestFormat {
    fn from_extension(extension: &str) -> Result<Self> {
        match extension {
            "toml" => Ok(Self::Toml),
            "yaml" | "yml" => Ok(Self::Yaml),
            other => bail!("unsupported framework manifest extension .{other}"),
        }
    }
}

fn validate_receiver_names(names: &[String]) -> Result<()> {
    anyhow::ensure!(
        names.iter().all(|name| {
            !name.trim().is_empty()
                && name
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        }),
        "route receiver names must be non-empty identifiers"
    );
    Ok(())
}
