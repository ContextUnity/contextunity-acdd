use serde::{Deserialize, Serialize};

pub use super::callable_signature::{CallableParameter, CallableSignature};
use super::framework_facts::{
    AnnotationReferenceFact, ComponentConfigurationFact, ComponentMacroFact, EndpointRequestFact,
    ExtractionRuleOrigin, FactoryResultFact, NamedBindingFact, ObjectOwnershipFact,
    SymbolAttachmentFact, TemplateContextFact, TypeOnlyImportFact, VueSlotFact,
};
use super::primitives::{is_false, ObjectMember, SourcePosition, TypeExpr};
pub use super::rust_projection::RustProjection;

fn deserialize_call_site<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<CallSiteEvidence>, D::Error> {
    let site = Option::<CallSiteEvidence>::deserialize(deserializer)?;
    let probe = ValueExpr::Call {
        callee: String::new(),
        site,
    };
    if !probe.valid_call_sites(0) {
        return Err(serde::de::Error::custom("invalid bounded call evidence"));
    }
    let ValueExpr::Call { site, .. } = probe else {
        unreachable!()
    };
    Ok(site)
}

impl ValueExpr {
    /// Checks only the additive call evidence; legacy value validation remains authoritative.
    pub fn valid_call_sites(&self, depth: usize) -> bool {
        if depth > 8 {
            return false;
        }
        match self {
            Self::Call {
                site: Some(site), ..
            } => {
                site.position.line > 0
                    && site.arguments.len() <= 4
                    && site.arguments.iter().all(StaticArgument::bounded)
                    && site
                        .arguments
                        .iter()
                        .map(StaticArgument::text_len)
                        .sum::<usize>()
                        <= 1024
                    && site
                        .receiver
                        .as_deref()
                        .is_none_or(|value| value.valid_call_sites(depth + 1))
            }
            Self::Await { value }
            | Self::Scoped { value, .. }
            | Self::Project { value, .. }
            | Self::RustField { value, .. }
            | Self::RustProject { value, .. }
            | Self::CallbackParam { callee: value, .. } => value.valid_call_sites(depth + 1),
            Self::BranchJoin { alternatives } => alternatives
                .iter()
                .all(|value| value.valid_call_sites(depth + 1)),
            _ => true,
        }
    }
}

impl StaticArgument {
    fn text_len(&self) -> usize {
        match self {
            Self::String { value } => value.len(),
            Self::Unknown => 0,
            Self::Value { value } => value.identity_name().map_or(0, str::len),
        }
    }

    fn bounded(&self) -> bool {
        (!matches!(self, Self::Value { value } if value.identity_name().is_none()))
            && self.text_len() <= 256
    }
}

impl ValueExpr {
    /// The name carried by an argument identity; `None` for any other shape.
    fn identity_name(&self) -> Option<&str> {
        match self {
            Self::Alias { name } => Some(name),
            Self::Construct { callee } | Self::Call { callee, site: None } => Some(callee),
            _ => None,
        }
    }
}

/// Bounded positional evidence for a canonical call.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallSiteEvidence {
    /// Original inner call start.
    pub position: SourcePosition,
    /// Statically represented nested call receiver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver: Option<Box<ValueExpr>>,
    /// At most four source-ordered positional arguments.
    pub arguments: Vec<StaticArgument>,
}

/// Literal or identity argument evidence; all other syntax remains unknown.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StaticArgument {
    /// A decoded, bounded string literal.
    String {
        /// Literal contents.
        value: String,
    },
    /// No static literal proof.
    Unknown,
    /// A plain name, constructor or direct call, for binding a callee's type variable.
    Value {
        /// `Alias`, `Construct`, or a `Call` without call-site evidence.
        value: Box<ValueExpr>,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
/// A bounded expression used to infer a value's type and provenance.
pub enum ValueExpr {
    /// A lexically proven Rust closure.
    RustClosure,
    /// Value with an explicit type annotation.
    Annotated {
        /// Annotated type.
        type_expr: TypeExpr,
    },
    /// Value created by a constructor call.
    Construct {
        /// Constructor expression.
        callee: String,
    },
    /// Value bound to another name.
    Alias {
        /// Referenced name.
        name: String,
    },
    /// Value returned by a call.
    Call {
        /// Called expression.
        callee: String,
        /// Optional original call evidence; legacy calls retain their behavior.
        #[serde(
            default,
            deserialize_with = "deserialize_call_site",
            skip_serializing_if = "Option::is_none"
        )]
        site: Option<CallSiteEvidence>,
    },
    /// Result obtained by awaiting an expression.
    Await {
        /// Awaited value expression.
        value: Box<ValueExpr>,
    },
    /// Element bound by a Python for-loop while its body executes.
    LoopElement {
        /// Statically named iterable.
        iterable: String,
        /// Exclusive end of the loop body.
        body_end: SourcePosition,
    },
    /// A lexical value available only until its enclosing block ends.
    Scoped {
        /// Value established inside the block.
        value: Box<ValueExpr>,
        /// Exclusive end of the lexical block.
        body_end: SourcePosition,
    },
    /// Values from every explicitly enumerated local control-flow path.
    BranchJoin {
        /// Each path's value, including `Unknown` for an unproven alternative.
        alternatives: Vec<ValueExpr>,
    },
    /// Value obtained from a receiver member.
    Field {
        /// Receiver expression.
        receiver: String,
        /// Accessed member name.
        member: String,
    },
    /// Member projected from a statically evaluated value.
    Project {
        /// Source value, such as a declared function call result.
        value: Box<ValueExpr>,
        /// Object pattern member name.
        member: String,
    },
    /// A field or tuple position projected from a Rust value.
    RustField {
        /// Source value.
        value: Box<ValueExpr>,
        /// Field name or tuple position.
        member: String,
    },
    /// A Rust-specific structural projection.
    RustProject {
        /// Source value.
        value: Box<ValueExpr>,
        /// Closed projection operation.
        operation: RustProjection,
    },
    /// Closure or callback parameter typed from a higher-order callee signature.
    CallbackParam {
        /// Higher-order callee expression whose signature supplies the callback parameter type.
        callee: Box<ValueExpr>,
        /// Zero-based argument index of the callback in the call.
        arg_index: usize,
        /// Zero-based parameter index inside the callback parameter list.
        param_index: usize,
    },
    /// Object value with known members.
    Object {
        /// Members retained by bounded value flow.
        members: Vec<ObjectMember>,
        /// Require the unshadowed JavaScript Object built-in for a frozen literal.
        #[serde(default, skip_serializing_if = "is_false")]
        builtin_guard: bool,
    },
    /// No value could be established.
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A source binding and its value at a position.
pub struct BindingFact {
    /// Bound name.
    pub name: String,
    /// Binding position.
    pub position: SourcePosition,
    /// Value assigned to the binding.
    pub value: ValueExpr,
    #[serde(default, skip_serializing_if = "is_false")]
    /// Whether conditional applies.
    pub conditional: bool,
}

impl BindingFact {
    /// Replaces the bound value with the declared `type_expr`.
    pub fn annotate(&mut self, type_expr: TypeExpr) {
        self.value = ValueExpr::Annotated { type_expr };
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A control-flow transfer value kept separately from source assignment facts.
pub struct BranchJoinFact {
    /// The joined local binding name.
    pub name: String,
    /// Position after the joined control-flow statement.
    pub position: SourcePosition,
    /// Values retained for each local control-flow alternative.
    pub value: ValueExpr,
    #[serde(default, skip_serializing_if = "is_false")]
    /// Whether the join is scoped to a conditional parent block.
    pub conditional: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A field assignment and its value at a position.
pub struct FieldFact {
    /// Assigned field name.
    pub name: String,
    /// Assignment position.
    pub position: SourcePosition,
    /// Assigned value.
    pub value: ValueExpr,
    #[serde(default, skip_serializing_if = "is_false")]
    /// Whether conditional applies.
    pub conditional: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// A declared element type for a collection initialized by a literal.
pub struct CollectionElementFact {
    /// The collection binding name.
    pub name: String,
    /// The binding position.
    pub position: SourcePosition,
    /// The declared element type.
    pub element_type: TypeExpr,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, Serialize)]
#[serde(default, deny_unknown_fields)]
/// Value-flow evidence collected for one scope.
pub struct ValueFlowFacts {
    /// Optional storage for less common scope and framework facts.
    #[serde(flatten, deserialize_with = "deserialize_framework_facts")]
    pub framework: Option<Box<FrameworkScopeFacts>>,
    /// Source-ordered local binding facts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<BindingFact>,
    /// Control-flow transfer facts, separate from source assignment writes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub branch_joins: Vec<BranchJoinFact>,
    /// Positions of completed immutable lexical initializers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub immutable_initializers: Vec<SourcePosition>,
    /// Optional return type value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeExpr>,
    /// Source-ordered field assignment facts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldFact>,
}

#[derive(Clone, Debug, Default)]
/// Less common scope facts, stored only when a scope needs them.
pub struct FrameworkScopeFacts {
    /// Rule-proven ownership of a factory-created object.
    pub object_ownership: Option<ObjectOwnershipFact>,
    /// The scope exceeded the semantic fact limit and cannot prove import flow.
    pub fact_limit_exceeded: bool,
    /// Explicit result type exposed only after awaiting an async callable.
    pub async_return_type: Option<TypeExpr>,
    /// Returned expression, when known.
    pub return_value: Option<ValueExpr>,
    /// Source position of the return, when known.
    pub return_position: Option<SourcePosition>,
    /// Optional alias type value.
    pub alias_type: Option<TypeExpr>,
    /// Typed callable signature metadata (parameters, callbacks, return type).
    pub callable_signature: Option<CallableSignature>,
    /// Tagged storage for infrequent framework and projection facts.
    pub facts: Vec<FrameworkFact>,
}

/// One infrequent framework or projection fact stored in a scope catalog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FrameworkFact {
    /// Callable-to-class attachment from a finite configured operation.
    SymbolAttachment(SymbolAttachmentFact),
    /// Factory binding to existing result member associations.
    FactoryResult(FactoryResultFact),
    /// Project-scoped named definition or reference.
    NamedBinding(NamedBindingFact),
    /// Directly attached URL and method observation.
    EndpointRequest(EndpointRequestFact),
    /// Static component configuration with the rule that admitted it.
    ComponentConfiguration(ComponentConfigurationFact),
    /// Rule that admitted a generated semantic scope or declaration.
    RuleOrigin(ExtractionRuleOrigin),
    /// Source-proven component macro invocation with its rule origin.
    ComponentMacro(ComponentMacroFact),
    /// Element annotation kept separately from literal value provenance.
    CollectionElement(CollectionElementFact),
    /// Typed Vue slot props declared by a module.
    VueSlot(VueSlotFact),
    /// Render context with exact imported providers and literal arguments.
    TemplateContext(TemplateContextFact),
    /// Import under a statically identified TYPE_CHECKING guard.
    TypeOnlyImport(TypeOnlyImportFact),
    /// Exact source position of a reference extracted from a type annotation.
    AnnotationReference(AnnotationReferenceFact),
}

const SCOPE_FACT_KEYS: [&str; 16] = [
    "bindings",
    "branch_joins",
    "immutable_initializers",
    "fields",
    "symbol_attachments",
    "factory_results",
    "named_bindings",
    "endpoint_requests",
    "component_macros",
    "rule_origins",
    "component_configurations",
    "collection_elements",
    "template_contexts",
    "type_only_imports",
    "annotation_references",
    "vue_slots",
];

/// Returns the total count of all bounded scope fact arrays.
pub fn scope_fact_count(facts: &ValueFlowFacts) -> usize {
    [
        facts.bindings.len(),
        facts.branch_joins.len(),
        facts.immutable_initializers.len(),
        facts.fields.len(),
        facts
            .framework
            .as_deref()
            .map_or(0, |framework| framework.facts.len()),
    ]
    .into_iter()
    .fold(0usize, usize::saturating_add)
}

/// Counts the same bounded arrays on a persisted value-flow object.
pub fn encoded_scope_fact_count(encoded: &serde_json::Value) -> usize {
    SCOPE_FACT_KEYS
        .into_iter()
        .map(|key| encoded[key].as_array().map_or(0, Vec::len))
        .fold(0usize, usize::saturating_add)
}

fn deserialize_framework_facts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<FrameworkScopeFacts>>, D::Error> {
    let facts = FrameworkScopeFacts::deserialize(deserializer)?;
    Ok((!facts.is_empty()).then(|| Box::new(facts)))
}

impl std::ops::Deref for ValueFlowFacts {
    type Target = FrameworkScopeFacts;

    fn deref(&self) -> &Self::Target {
        static EMPTY: FrameworkScopeFacts = FrameworkScopeFacts {
            object_ownership: None,
            fact_limit_exceeded: false,
            async_return_type: None,
            return_value: None,
            return_position: None,
            alias_type: None,
            callable_signature: None,
            facts: Vec::new(),
        };
        self.framework.as_deref().unwrap_or(&EMPTY)
    }
}

impl std::ops::DerefMut for ValueFlowFacts {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.framework.get_or_insert_with(Default::default)
    }
}

impl PartialEq for ValueFlowFacts {
    fn eq(&self, other: &Self) -> bool {
        std::ops::Deref::deref(self) == std::ops::Deref::deref(other)
            && self.bindings == other.bindings
            && self.branch_joins == other.branch_joins
            && self.immutable_initializers == other.immutable_initializers
            && self.return_type == other.return_type
            && self.fields == other.fields
    }
}

impl ValueFlowFacts {
    pub fn deserialize_for_scope(
        encoded: &serde_json::Value,
        classic_global: bool,
    ) -> Result<Self, serde_json::Error> {
        if classic_global {
            if let Some(object) = encoded.as_object() {
                let entries = object
                    .iter()
                    .filter(|(key, value)| {
                        !(matches!(key.as_str(), "bindings" | "fields") && value.is_null())
                    })
                    .map(|(key, value)| (key.as_str(), value));
                return Self::deserialize(serde::de::value::MapDeserializer::new(entries));
            }
        }
        Self::deserialize(encoded)
    }

    /// Reports whether empty applies.
    pub fn is_empty(&self) -> bool {
        self.framework
            .as_deref()
            .is_none_or(FrameworkScopeFacts::is_empty)
            && self.bindings.is_empty()
            && self.branch_joins.is_empty()
            && self.immutable_initializers.is_empty()
            && self.return_type.is_none()
            && self.fields.is_empty()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
/// An exported name and its local binding or source module.
pub struct ExportBinding {
    /// Exported name.
    pub name: String,
    /// Optional local value.
    pub local: Option<String>,
    /// Optional module value.
    pub module: Option<String>,
    #[serde(default)]
    /// Whether type only applies.
    pub type_only: bool,
    #[serde(default)]
    /// Whether star applies.
    pub star: bool,
}
impl FrameworkFact {
    pub(in crate::semantic) fn symbol_attachment(&self) -> Option<&SymbolAttachmentFact> {
        if let Self::SymbolAttachment(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn symbol_attachment_mut(
        &mut self,
    ) -> Option<&mut SymbolAttachmentFact> {
        if let Self::SymbolAttachment(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn factory_result(&self) -> Option<&FactoryResultFact> {
        if let Self::FactoryResult(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn named_binding(&self) -> Option<&NamedBindingFact> {
        if let Self::NamedBinding(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn named_binding_mut(&mut self) -> Option<&mut NamedBindingFact> {
        if let Self::NamedBinding(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn endpoint_request(&self) -> Option<&EndpointRequestFact> {
        if let Self::EndpointRequest(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn component_configuration(
        &self,
    ) -> Option<&ComponentConfigurationFact> {
        if let Self::ComponentConfiguration(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn rule_origin(&self) -> Option<&ExtractionRuleOrigin> {
        if let Self::RuleOrigin(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn component_macro(&self) -> Option<&ComponentMacroFact> {
        if let Self::ComponentMacro(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn collection_element(&self) -> Option<&CollectionElementFact> {
        if let Self::CollectionElement(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn vue_slot(&self) -> Option<&VueSlotFact> {
        if let Self::VueSlot(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn template_context(&self) -> Option<&TemplateContextFact> {
        if let Self::TemplateContext(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn type_only_import(&self) -> Option<&TypeOnlyImportFact> {
        if let Self::TypeOnlyImport(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    pub(in crate::semantic) fn annotation_reference(&self) -> Option<&AnnotationReferenceFact> {
        if let Self::AnnotationReference(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
}

impl FrameworkScopeFacts {
    /// Records the declared type alias unless one is already recorded.
    pub fn set_alias_type_if_none(&mut self, alias_type: Option<TypeExpr>) {
        if self.alias_type.is_none() {
            self.alias_type = alias_type;
        }
    }

    /// Records the latest return source position.
    pub fn set_return_position(&mut self, position: SourcePosition) {
        self.return_position = Some(position);
    }

    pub fn push(&mut self, fact: impl Into<FrameworkFact>) {
        self.facts.push(fact.into());
    }

    pub fn is_empty(&self) -> bool {
        self.object_ownership.is_none()
            && !self.fact_limit_exceeded
            && self.async_return_type.is_none()
            && self.return_value.is_none()
            && self.return_position.is_none()
            && self.alias_type.is_none()
            && self
                .callable_signature
                .as_ref()
                .is_none_or(CallableSignature::is_empty)
            && self.facts.is_empty()
    }

    pub(super) fn offset_fact_positions(&mut self, offset: usize) {
        if let Some(position) = &mut self.return_position {
            position.offset_line(offset);
        }
        let offset_position = |position: &mut SourcePosition| {
            position.offset_line(offset);
        };
        for fact in &mut self.facts {
            match fact {
                FrameworkFact::SymbolAttachment(fact) => offset_position(&mut fact.position),
                FrameworkFact::FactoryResult(fact) => {
                    offset_position(&mut fact.position);
                    for member in &mut fact.members {
                        offset_position(&mut member.position);
                    }
                }
                FrameworkFact::NamedBinding(fact) => offset_position(&mut fact.position),
                FrameworkFact::EndpointRequest(fact) => offset_position(&mut fact.position),
                FrameworkFact::ComponentMacro(fact) => offset_position(&mut fact.position),
                FrameworkFact::CollectionElement(fact) => offset_position(&mut fact.position),
                FrameworkFact::VueSlot(fact) => offset_position(&mut fact.position),
                FrameworkFact::TemplateContext(fact) => offset_position(&mut fact.position),
                FrameworkFact::TypeOnlyImport(fact) => offset_position(&mut fact.position),
                FrameworkFact::AnnotationReference(fact) => offset_position(&mut fact.position),
                FrameworkFact::ComponentConfiguration(_) | FrameworkFact::RuleOrigin(_) => {}
            }
        }
    }

    pub fn symbol_attachments(&self) -> impl Iterator<Item = &SymbolAttachmentFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::symbol_attachment)
    }
    pub fn symbol_attachments_mut(&mut self) -> impl Iterator<Item = &mut SymbolAttachmentFact> {
        self.facts
            .iter_mut()
            .filter_map(FrameworkFact::symbol_attachment_mut)
    }

    pub fn factory_results(&self) -> impl Iterator<Item = &FactoryResultFact> + Clone {
        self.facts.iter().filter_map(FrameworkFact::factory_result)
    }

    pub fn named_bindings(&self) -> impl Iterator<Item = &NamedBindingFact> + Clone {
        self.facts.iter().filter_map(FrameworkFact::named_binding)
    }
    pub fn named_bindings_mut(&mut self) -> impl Iterator<Item = &mut NamedBindingFact> {
        self.facts
            .iter_mut()
            .filter_map(FrameworkFact::named_binding_mut)
    }

    pub fn endpoint_requests(&self) -> impl Iterator<Item = &EndpointRequestFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::endpoint_request)
    }

    pub fn component_configurations(
        &self,
    ) -> impl Iterator<Item = &ComponentConfigurationFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::component_configuration)
    }

    pub fn rule_origins(&self) -> impl Iterator<Item = &ExtractionRuleOrigin> + Clone {
        self.facts.iter().filter_map(FrameworkFact::rule_origin)
    }

    pub fn component_macros(&self) -> impl Iterator<Item = &ComponentMacroFact> + Clone {
        self.facts.iter().filter_map(FrameworkFact::component_macro)
    }

    pub fn collection_elements(&self) -> impl Iterator<Item = &CollectionElementFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::collection_element)
    }

    pub fn vue_slots(&self) -> impl Iterator<Item = &VueSlotFact> + Clone {
        self.facts.iter().filter_map(FrameworkFact::vue_slot)
    }

    pub fn template_contexts(&self) -> impl Iterator<Item = &TemplateContextFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::template_context)
    }
    pub fn template_contexts_mut(&mut self) -> impl Iterator<Item = &mut TemplateContextFact> {
        self.facts.iter_mut().filter_map(|fact| {
            if let FrameworkFact::TemplateContext(value) = fact {
                Some(value)
            } else {
                None
            }
        })
    }

    pub fn type_only_imports(&self) -> impl Iterator<Item = &TypeOnlyImportFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::type_only_import)
    }

    pub fn annotation_references(&self) -> impl Iterator<Item = &AnnotationReferenceFact> + Clone {
        self.facts
            .iter()
            .filter_map(FrameworkFact::annotation_reference)
    }
}
