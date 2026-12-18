//! Framework, component, and named-binding facts attached to scopes.

use super::primitives::{
    bounded_projection_vector, is_false, ObjectMember, SourcePosition, StaticString, TypeExpr,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Identity of the validated manifest operation that produced an extraction fact.
pub struct ExtractionRuleOrigin {
    /// Manifest filename identity.
    pub pack: String,
    /// Rule identity within the manifest.
    pub rule: String,
}

impl ExtractionRuleOrigin {
    pub fn new(pack: &str, rule: &str) -> Self {
        Self {
            pack: pack.to_owned(),
            rule: rule.to_owned(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Same-object ownership admitted by a current factory operation.
pub struct ObjectOwnershipFact {
    /// Actual manifest operation identity.
    pub origin: ExtractionRuleOrigin,
    /// Lexical global binding that must remain unshadowed, when configured.
    pub guard: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
/// Finite existing component macro behaviors.
pub enum ComponentMacroRole {
    /// Produces component input fields.
    Props,
    /// Produces a setup callable.
    Emits,
    /// Declares typed slot inputs.
    Slots,
    /// A recognized call with no additional extraction role.
    Marker,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A source-proven component macro invocation in script setup.
pub struct ComponentMacroFact {
    /// Effective operation identity.
    pub origin: ExtractionRuleOrigin,
    /// Existing finite macro behavior.
    pub role: ComponentMacroRole,
    /// Configured lexical callee, independent of its semantic role.
    pub callee: String,
    /// Optional source binding receiving the result.
    pub binding: Option<String>,
    /// Source call occurrence.
    pub position: SourcePosition,
    /// Existing non-object props type argument, when present.
    pub annotation: Option<TypeExpr>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A literal template context passed to an exactly imported render provider.
pub struct TemplateContextFact {
    /// Current rule identity; legacy facts without it cannot establish a provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<ExtractionRuleOrigin>,
    /// The unique AST import binding called by this render expression.
    pub import_alias: String,
    /// The literal template target relative to the provider file.
    pub target: String,
    /// Parser-normalized project path for downstream dependency and linker consumers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    /// Literal dictionary keys available to the rendered template.
    pub keys: Vec<String>,
    /// The position of the source-proven render call.
    pub position: SourcePosition,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Static configuration admitted by one current component environment operation.
pub struct ComponentConfigurationFact {
    /// Manifest operation identity.
    pub origin: ExtractionRuleOrigin,
    /// Whether conventional component discovery remains enabled.
    pub enabled: bool,
    /// Literal configured modules admitted by the operation.
    pub modules: Vec<String>,
    /// Proven default-root callable configuration; absence establishes no authority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callable_imports: Option<CallableImportConfiguration>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Finite independent switches for implicit callable discovery.
pub struct CallableImportConfiguration {
    /// Implicit named imports are enabled.
    pub enabled: bool,
    /// Immediate provider discovery is enabled.
    pub scan: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A Python import beneath a syntactic type-checking guard.
pub struct TypeOnlyImportFact {
    /// The lexical name bound by the import.
    pub alias: String,
    /// The import statement position.
    pub position: SourcePosition,
    /// Lexical guard import that requires provider verification.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard_import: Option<GuardImportFact>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// Import binding whose provider must be verified before annotation admission.
pub struct GuardImportFact {
    /// The lexical name bound by the import.
    pub alias: String,
    /// The import statement position.
    pub position: SourcePosition,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A name read from a Python annotation AST node.
pub struct AnnotationReferenceFact {
    /// The referenced type expression.
    pub expression: String,
    /// The exact source position of that expression.
    pub position: SourcePosition,
    /// AST-proven value namespace query, rather than a type namespace annotation.
    #[serde(default, skip_serializing_if = "is_false")]
    pub value_query: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A typed prop declared by a Vue component slot.
pub struct VueSlotFact {
    /// AST-declared slot name.
    pub slot: String,
    /// AST-declared slot prop binding.
    pub binding: String,
    /// Declaration position in the provider module.
    pub position: SourcePosition,
    /// Type resolved in the provider module's lexical scope.
    pub type_expr: TypeExpr,
}

/// Symbol authority retained from an existing declaration or lexical expression.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SymbolOperand {
    /// Existing canonical declaration.
    Node {
        /// Declaration ID.
        id: String,
    },
    /// A name requiring ordinary symbol resolution.
    Name {
        /// Lexical expression.
        expression: String,
    },
    /// An observed operand without a proven symbol.
    Unknown,
}

/// Finite relations produced by symbol attachments.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentRelation {
    /// Callable uses a model class.
    UsesModel,
    /// Handler references an exception class.
    References,
}

/// A configured callable-to-class attachment.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolAttachmentFact {
    /// Effective rule identity.
    pub origin: ExtractionRuleOrigin,
    /// Source occurrence.
    pub position: SourcePosition,
    /// Real callable or lexical handler operand.
    pub source: SymbolOperand,
    /// Real class operand.
    pub target: SymbolOperand,
    /// Configured finite relation.
    pub relation: AttachmentRelation,
}

/// Members exposed when the uniquely bound factory is called.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryResultFact {
    /// Effective rule identity.
    pub origin: ExtractionRuleOrigin,
    /// Factory call occurrence.
    pub position: SourcePosition,
    /// Existing local factory binding.
    pub binding: String,
    /// Optional effective module required at both provider and consumer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured_module: Option<String>,
    /// Actual declaration positions of projected members.
    #[serde(deserialize_with = "bounded_projection_vector")]
    pub members: Vec<ObjectMember>,
}

/// Expected declaration kind for a named registration.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NamedTargetKind {
    /// Existing object owner.
    Object,
    /// Existing named or inline callable.
    Callable,
    /// Existing embedded event scope.
    ListenerScope,
}

/// A definition or reference in a literal-key domain.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NamedBindingRole {
    /// Registers an existing symbol.
    Definition {
        /// Registered symbol operand.
        target: SymbolOperand,
        /// Required declaration kind.
        target_kind: NamedTargetKind,
    },
    /// Registers a callable through a canonically type-proven registry receiver.
    RegistryDefinition {
        /// Lexical receiver at the registration occurrence.
        receiver: SymbolOperand,
        /// Existing callable declaration operand.
        target: SymbolOperand,
    },
    /// Reads a key in the configured domain.
    Reference,
}

/// Source-proven registration or reference with explicit uncertainty.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NamedBindingFact {
    /// Effective rule identity.
    pub origin: ExtractionRuleOrigin,
    /// Source occurrence.
    pub position: SourcePosition,
    /// Effective project-scoped key domain.
    pub domain: String,
    /// Known key or observed unknown key.
    pub key: StaticString,
    /// Definition authority or reference.
    pub role: NamedBindingRole,
}

/// Independently retained identity of a canonical definition lost to scope limits.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NamedDefinitionUncertainty {
    pub domain: String,
    pub key: StaticString,
    pub origin: ExtractionRuleOrigin,
}

/// A directly attached request with independently proven URL and method.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EndpointRequestFact {
    /// Effective rule identity.
    pub origin: ExtractionRuleOrigin,
    /// Source occurrence.
    pub position: SourcePosition,
    /// Local literal URL or explicit uncertainty.
    pub url: StaticString,
    /// Literal normalized method or explicit uncertainty.
    pub method: StaticString,
}
