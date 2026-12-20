use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::activation::ActivationCondition;
use super::projections::{Api, NamedBindingForm};

mod return_types;
pub use return_types::{ReceiverTypeRule, ReturnTypeNode, ReturnTypeSpec};

/// Bounded extraction operations; every API and keyword choice is input data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxRule {
    #[serde(skip)]
    pub pack: String,
    pub id: acdd_core::contracts::ids::RuleId,
    pub language: String,
    #[serde(default)]
    pub package_family: Option<String>,
    #[serde(default)]
    pub activation: Vec<ActivationCondition>,
    /// Compatibility labels only; admission and provenance use pack and rule identity.
    #[serde(default)]
    pub display: SyntaxDisplay,
    pub operation: SyntaxOperation,
}

/// Display labels for syntax rules.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntaxDisplay {
    pub builtin: Option<String>,
    pub autoimport: Option<String>,
    pub library: Option<String>,
    pub component: Option<String>,
}

/// Syntax operations supported by framework manifests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SyntaxOperation {
    FileRoute {
        directory: String,
        extension: String,
        index: String,
        method: String,
    },
    FactoryMembers {
        callee: Api,
        argument: usize,
        #[serde(default)]
        shape: FactoryShape,
        #[serde(default)]
        configured_module: Option<String>,
        #[serde(default)]
        state_member: String,
        #[serde(default)]
        actions_member: String,
    },
    NamedBinding {
        domain: String,
        binding: NamedBindingForm,
    },
    RenderContext {
        package: String,
        module: String,
        export: String,
        target_argument: usize,
        context_argument: usize,
        argument_count: usize,
    },
    NamedRouteCall {
        module: String,
        export: String,
        argument: usize,
        expression_prefix: String,
    },
    ReceiverRegistration {
        module: String,
        constructors: Vec<String>,
        member: String,
        path_argument: usize,
        handler_argument: usize,
        name_keyword: String,
    },
    DecoratedRegistration {
        modules: Vec<String>,
        constructor: String,
        member: String,
        name_keyword: String,
        provider: String,
        #[serde(default)]
        imported_decorator: bool,
        #[serde(default)]
        category: RegistrationCategory,
    },
    ClassMethodRegistration {
        module: String,
        base: String,
        member: String,
        provider: String,
    },
    CommandDispatch {
        module: String,
        field_attribute: String,
        field_marker: String,
        parser_derive: String,
        subcommand_derive: String,
        parse_method: String,
    },
    AttributeRegistration {
        modules: Vec<String>,
        attributes: std::collections::BTreeMap<String, String>,
        provider: String,
        #[serde(default)]
        category: AttributeRegistrationKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name_key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path_argument: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method_key: Option<String>,
    },
    RouteBuilderCall {
        module: String,
        builders: Vec<String>,
        #[serde(default = "default_builder_constructors")]
        builder_constructors: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        builder_factories: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        chain_methods: Vec<String>,
        route_method: String,
        path_argument: usize,
        handler_argument: usize,
        handler_modules: Vec<String>,
        handler_methods: std::collections::BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_method: Option<String>,
        provider: String,
    },
    TestRunner {
        modules: Vec<String>,
        members: Vec<String>,
    },
    TemplateLoader {
        package: String,
        module: String,
        environment: String,
        loader: String,
        loader_keyword: String,
    },
    TemplateLibrary {
        directory: String,
        module: String,
        constructor: String,
        members: std::collections::BTreeMap<String, String>,
        name_keyword: String,
    },
    ObjectFactory {
        callees: Vec<String>,
        #[serde(default)]
        unshadowed_globals: Vec<String>,
    },
    ImplicitReceivers {
        names: Vec<String>,
    },
    ImplicitBuiltins {
        names: Vec<String>,
    },
    ReceiverType {
        receiver: ReceiverTypeRule,
    },
    ComponentEnvironment {
        package: String,
        config_file: String,
        config_callee: String,
        enabled_key: String,
        modules_key: String,
        directory: String,
        extension: String,
        virtual_module: String,
        autoimports: Vec<String>,
        builtins: Vec<String>,
        modules: std::collections::BTreeMap<String, ComponentModule>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        callable_imports: Option<CallableImports>,
    },
    ComponentOptions {
        module: String,
        export: String,
        components_key: String,
    },
    ComponentMacros {
        props: String,
        emits: String,
        slots: String,
        markers: Vec<String>,
    },
    RouteObject {
        collection: String,
        path_key: String,
        handler_key: String,
        method: String,
    },
    HttpClientCall {
        callee: String,
        receivers: Vec<String>,
        methods: std::collections::BTreeMap<String, String>,
        default_method: String,
        url_key: String,
        method_key: String,
        relative_prefixes: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target_context: Option<HttpTargetContext>,
    },
    TemplateNamedRoute {
        tag: String,
        expression_prefix: String,
    },
    TemplateSymbols {
        requires_loader: bool,
        tags: Vec<String>,
        filters: Vec<String>,
        libraries: Vec<String>,
        library_routes: std::collections::BTreeMap<String, String>,
    },
    TemplateDialect {
        dialect: TemplateDialect,
    },
    HtmlRequestAttributes {
        request_node: String,
        context_node: String,
        namespace: String,
        context_label: String,
        prefixes: Vec<String>,
        methods: std::collections::BTreeMap<String, String>,
        contexts: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        value_dynamic_prefixes: Vec<String>,
    },
    HtmlScriptAttributes {
        event_prefixes: Vec<String>,
        object_attribute: String,
        event_scope: String,
        object_scope: String,
    },
}

/// Semantic category of a configured decorated registration.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationCategory {
    #[default]
    Tool,
    CliCommand,
    EventHandler,
}

/// Semantic category of a declarative Rust attribute registration.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttributeRegistrationKind {
    #[default]
    Tool,
    Route,
    CliCommand,
    EventHandler,
}

/// HTTP target context configuration for framework operations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpTargetContext {
    /// Request owner file paths.
    pub request_owners: Vec<String>,
    /// Route owner file paths.
    pub route_owners: Vec<String>,
}

impl HttpTargetContext {
    pub(super) fn validate(&self) -> Result<()> {
        for owners in [&self.request_owners, &self.route_owners] {
            let mut seen = std::collections::BTreeSet::new();
            ensure!(
                !owners.is_empty()
                    && owners.len() <= 128
                    && owners
                        .iter()
                        .all(|path| super::projections::confined_path(path, false)
                            && seen.insert(path)),
                "invalid HTTP target context owners"
            );
        }
        Ok(())
    }
}

pub(super) fn normal_relative_dir(dir: &str) -> bool {
    !dir.starts_with('/')
        && dir
            .split('/')
            .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
}

pub(super) fn uppercase_methods<'a>(methods: impl IntoIterator<Item = &'a str>) -> bool {
    methods
        .into_iter()
        .all(|m| !m.is_empty() && m.chars().all(|ch| ch.is_ascii_uppercase()))
}

pub(super) fn key_identifier(value: &str) -> bool {
    super::projections::identifier(value, false)
}

fn default_builder_constructors() -> Vec<String> {
    vec!["new".to_owned(), "default".to_owned()]
}

pub(super) fn valid_rust_mod(m: &str) -> bool {
    !m.is_empty() && m.split("::").all(key_identifier)
}

pub(super) fn valid_rust_mods(mods: &[String], max: usize) -> bool {
    !mods.is_empty() && mods.len() <= max && mods.iter().all(|m| valid_rust_mod(m))
}

pub(super) fn is_ident_like(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn validate_component_export(export: &ComponentExport) -> bool {
    super::semantic::normal_relative_path(&export.directory)
        && export.directory.len() <= 256
        && export.extension == ".ts"
}

/// Component module configuration for UI frameworks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentModule {
    /// Package identifier.
    pub package: String,
    /// Recognized component names.
    pub components: Vec<String>,
    /// Export configurations.
    #[serde(default)]
    pub exports: Vec<ComponentExport>,
    /// Call result bindings.
    #[serde(default)]
    pub call_results: std::collections::BTreeMap<String, Vec<String>>,
}

impl ComponentModule {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            !self.package.is_empty()
                && self
                    .components
                    .iter()
                    .all(|name| !name.is_empty() && !name.chars().any(char::is_whitespace)),
            "invalid component module"
        );
        ensure!(
            self.exports.len() <= 32 && self.call_results.len() <= 128,
            "component module result descriptors exceed limit"
        );
        ensure!(
            self.exports.iter().all(validate_component_export),
            "invalid component export path"
        );
        for (callee, members) in &self.call_results {
            let unique: std::collections::BTreeSet<_> = members.iter().collect();
            ensure!(
                key_identifier(callee)
                    && !members.is_empty()
                    && members.len() <= 128
                    && unique.len() == members.len()
                    && members.iter().all(|name| key_identifier(name)),
                "invalid component call result"
            );
        }
        Ok(())
    }
}

/// Component export directory and extension rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentExport {
    /// Target directory.
    pub directory: String,
    /// Target file extension.
    pub extension: String,
}

/// Callable imports configuration for components.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallableImports {
    /// Export selectors.
    pub exports: Vec<ComponentExport>,
    /// Import alias names.
    pub aliases: Vec<String>,
    /// Options key name.
    pub options_key: String,
    /// Enabled key name.
    pub enabled_key: String,
    /// Scan key name.
    pub scan_key: String,
    /// Unsupported key names.
    pub unsupported_keys: Vec<String>,
}

impl CallableImports {
    pub(super) fn validate(&self) -> Result<()> {
        let unique_exports: std::collections::BTreeSet<_> = self
            .exports
            .iter()
            .map(|export| (&export.directory, &export.extension))
            .collect();
        ensure!(
            !self.exports.is_empty()
                && self.exports.len() <= 16
                && unique_exports.len() == self.exports.len(),
            "invalid callable export selectors"
        );
        ensure!(
            self.exports.iter().all(validate_component_export),
            "invalid callable export path"
        );
        let aliases: std::collections::BTreeSet<_> = self.aliases.iter().collect();
        ensure!(
            self.aliases.len() <= 8
                && aliases.len() == self.aliases.len()
                && self.aliases.iter().all(|alias| !alias.is_empty()
                    && alias.len() <= 128
                    && alias.ends_with('/')
                    && !alias.contains('\\')
                    && !alias.chars().any(char::is_control)
                    && normal_relative_dir(alias.trim_end_matches('/'))),
            "invalid callable import aliases"
        );
        ensure!(
            key_identifier(&self.options_key)
                && key_identifier(&self.enabled_key)
                && key_identifier(&self.scan_key)
                && self.enabled_key != self.scan_key,
            "invalid callable import keys"
        );
        let unsupported: std::collections::BTreeSet<_> = self.unsupported_keys.iter().collect();
        ensure!(
            self.unsupported_keys.len() <= 16
                && unsupported.len() == self.unsupported_keys.len()
                && self.unsupported_keys.iter().all(|path| path.len() <= 128
                    && path.split('.').count() <= 4
                    && path.split('.').all(key_identifier)),
            "invalid unsupported callable import paths"
        );
        Ok(())
    }
}

/// Factory shape pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryShape {
    /// Options object shape.
    #[default]
    Options,
    /// Setup return object shape.
    SetupReturn,
}

/// Parsed return-type AST compiled once at manifest load time.
/// Template dialect configuration for HTML-family languages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateDialect {
    /// Template directory.
    pub directory: String,
    /// Assignment keyword.
    pub assignment: String,
    /// Function keyword.
    pub function: String,
    /// Import keyword.
    pub import: String,
    /// From keyword.
    pub from: String,
    /// Alias keyword.
    pub alias: String,
    /// Load keyword.
    pub load: String,
    /// Include keyword.
    pub include: String,
    /// Extends keyword.
    pub extends: String,
    /// Scope opening tags.
    pub scope_open: Vec<String>,
    /// Scope closing tags.
    pub scope_close: Vec<String>,
}

impl SyntaxRule {
    pub(crate) fn provenance(&self) -> RuleProvenance<'_> {
        RuleProvenance::new(&self.pack, self.id.as_str())
    }
    pub(crate) fn key(&self) -> String {
        serde_json::to_string(&(&self.pack, &self.id)).expect("rule identity strings serialize")
    }
    pub(crate) fn activation_family(&self) -> Option<crate::languages::types::LanguageFamily> {
        match self.package_family.as_deref() {
            Some(family) => crate::languages::types::Ecosystem::from_family(family)
                .and_then(|ecosystem| ecosystem.families().first().copied()),
            None => crate::languages::types::LanguageFamily::of_language(&self.language),
        }
    }
}

/// Rule identity carried by linker evidence; `Display` is the only place the `; rule:<pack>:<rule>` suffix is spelled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RuleProvenance<'a> {
    pack: &'a str,
    rule: &'a str,
}

impl<'a> RuleProvenance<'a> {
    pub(crate) fn of(
        origin: &'a crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    ) -> Self {
        Self::new(&origin.pack, &origin.rule)
    }

    fn new(pack: &'a str, rule: &'a str) -> Self {
        Self { pack, rule }
    }
}

impl std::fmt::Display for RuleProvenance<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "; rule:{}:{}", self.pack, self.rule)
    }
}
