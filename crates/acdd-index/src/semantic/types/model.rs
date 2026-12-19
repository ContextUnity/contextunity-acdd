use serde::{Deserialize, Serialize};

use super::framework_facts::{
    AnnotationReferenceFact, ComponentConfigurationFact, ComponentMacroFact, EndpointRequestFact,
    ExtractionRuleOrigin, FactoryResultFact, NamedBindingFact, ObjectOwnershipFact,
    SymbolAttachmentFact, TemplateContextFact, TypeOnlyImportFact, VueSlotFact,
};
use super::primitives::{is_false, ObjectMember, SourcePosition, TypeExpr};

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
                    && site.arguments.iter().all(|argument| match argument {
                        StaticArgument::String { value } => value.len() <= 256,
                        StaticArgument::Unknown => true,
                    })
                    && site
                        .arguments
                        .iter()
                        .map(|argument| match argument {
                            StaticArgument::String { value } => value.len(),
                            StaticArgument::Unknown => 0,
                        })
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

/// Literal argument evidence; all other syntax remains unknown.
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
}

/// Closed Rust-only structural value projections.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RustProjection {
    /// A generic deserializer call.
    GenericCall,
    /// An array literal.
    Array,
    /// A tuple literal.
    Tuple,
    /// A complete branch join.
    BranchJoin,
    /// Dereference a Rust value.
    Dereference,
    /// Construct a vector from a known element.
    Vector,
    /// Wrap a value in Some.
    Some,
    /// Wrap a value in Ok.
    Ok,
    /// Apply a closure through map.
    ClosureMap,
    /// Apply a closure through and_then.
    ClosureAndThen,
    /// Apply a closure through filter_map.
    ClosureFilterMap,
    /// Apply a closure through flat_map.
    ClosureFlatMap,
    /// Select an item from a flat-mapped value.
    FlatMapItem,
    /// Apply a closure with a fallback.
    ClosureMapOr,
    /// The row supplied to a database query closure.
    ClosureRow,
    /// An entry supplied to a filter_entry closure.
    FilterEntryItem,
    /// The element yielded to a Rust iteration or closure.
    IteratorItem,
    /// The value supplied by a thread-local key.
    LocalKey,
    /// The error payload of a Result value.
    ErrorPayload,
    /// Index using a string key or an unknown index expression.
    Index,
    /// Index a sequence by element.
    ElementIndex,
    /// Index a sequence by a range.
    RangeSlice,
    /// A checked range lookup on a string or sequence.
    GetRange,
    /// Map a string trimming function over a Rust value.
    MapTrim,
    /// Map conversion to an owned string over a Rust value.
    MapString,
    /// Unwrap with a string literal fallback.
    UnwrapOrStr,
    /// Map with a string literal fallback.
    MapOrStr,
    /// Map a value's string accessor.
    MapAsStr,
    /// Map a value's unsigned integer accessor.
    MapU64,
    /// Map a value's signed integer accessor.
    MapI64,
    /// Map a value's boolean accessor.
    MapBool,
    /// Map a path or OS-string accessor to a string slice.
    MapPathStr,
    /// Map conversion to an owned path.
    MapPathBuf,
    /// Map cloning over an iterator or wrapper.
    MapCloned,
    /// Filter an iterator by successful Result payloads.
    FilterMapOk,
    /// Map a JSON array accessor.
    MapArray,
    /// Map a JSON object accessor.
    MapObject,
    /// Map a TOML table accessor.
    MapTomlTable,
    /// An and_then closure that returns its argument through unshadowed Some.
    IdentitySome,
    /// A reference expression.
    Reference {
        /// Whether the reference is mutable.
        mutable: bool,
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

fn default_unknown_type() -> TypeExpr {
    TypeExpr::Unknown
}

fn is_unknown_type(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Unknown)
}

/// Typed positional parameter in a [`CallableSignature`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableParameter {
    /// Parameter identifier when statically named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Annotated parameter type (`TypeExpr::Unknown` when unannotated).
    #[serde(
        default = "default_unknown_type",
        skip_serializing_if = "is_unknown_type"
    )]
    pub type_expr: TypeExpr,
    /// Typed callback argument types when this parameter accepts a higher-order callable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub callback_params: Vec<TypeExpr>,
}

/// Language-agnostic typed signature metadata for a callable declaration.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableSignature {
    /// Whether the callable declares a receiver parameter (`self`, `cls`, `this`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_receiver: bool,
    /// Non-receiver positional parameters in declaration order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<CallableParameter>,
    /// Declared return type, when explicitly annotated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeExpr>,
}

impl CallableSignature {
    /// Returns `true` when the signature carries no receiver, parameter, or return metadata.
    pub fn is_empty(&self) -> bool {
        !self.has_receiver && self.params.is_empty() && self.return_type.is_none()
    }

    /// Returns `true` when parameter and callback arity stay within cache safety bounds.
    pub fn valid(&self) -> bool {
        self.params.len() <= 128
            && self
                .params
                .iter()
                .all(|param| param.callback_params.len() <= 32)
    }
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

impl ValueFlowFacts {
    pub fn push_binding(&mut self, binding: BindingFact) {
        self.bindings.push(binding);
    }

    pub fn push_field(&mut self, field: FieldFact) {
        self.fields.push(field);
    }

    /// Replaces the bindings receiving a component macro's result with its declared annotation.
    pub fn annotate_macro_bindings(&mut self, fact: &ComponentMacroFact) {
        let (Some(binding), Some(annotation)) = (&fact.binding, &fact.annotation) else {
            return;
        };
        for value in &mut self.bindings {
            if value.name == *binding
                && matches!(&value.value, ValueExpr::Call { callee, .. } if *callee == fact.callee)
            {
                value.annotate(annotation.clone());
            }
        }
    }

    /// Records the declared return type unless one is already recorded.
    pub fn set_return_type_if_none(&mut self, return_type: Option<TypeExpr>) {
        if self.return_type.is_none() {
            self.return_type = return_type;
        }
    }

    /// Orders bindings and fields deterministically by position, then name.
    pub fn sort_facts(&mut self) {
        self.bindings.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.name.cmp(&right.name))
        });
        self.fields.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.name.cmp(&right.name))
        });
    }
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

    /// Performs offset lines.
    pub fn offset_lines(&mut self, offset: usize) {
        if let Some(framework) = self.framework.as_mut() {
            framework.offset_fact_positions(offset);
        }
        for position in self
            .bindings
            .iter_mut()
            .map(|fact| &mut fact.position)
            .chain(self.branch_joins.iter_mut().map(|fact| &mut fact.position))
            .chain(self.immutable_initializers.iter_mut())
            .chain(self.fields.iter_mut().map(|fact| &mut fact.position))
        {
            position.line = position.line.saturating_add(offset);
        }
        fn offset_members(value: &mut ValueExpr, offset: usize) {
            match value {
                ValueExpr::Call {
                    site: Some(site), ..
                } => {
                    site.position.line = site.position.line.saturating_add(offset);
                    if let Some(receiver) = site.receiver.as_deref_mut() {
                        offset_members(receiver, offset);
                    }
                }
                ValueExpr::Object { members, .. } => {
                    for member in members {
                        member.position.line = member.position.line.saturating_add(offset);
                    }
                }
                ValueExpr::Scoped { value, .. }
                | ValueExpr::Project { value, .. }
                | ValueExpr::CallbackParam { callee: value, .. } => {
                    offset_members(value, offset);
                }
                ValueExpr::BranchJoin { alternatives } => {
                    for alternative in alternatives {
                        offset_members(alternative, offset);
                    }
                }
                _ => {}
            }
        }
        for value in self
            .bindings
            .iter_mut()
            .map(|fact| &mut fact.value)
            .chain(self.branch_joins.iter_mut().map(|fact| &mut fact.value))
            .chain(self.fields.iter_mut().map(|fact| &mut fact.value))
        {
            offset_members(value, offset);
        }
        if let Some(value) = self
            .framework
            .as_mut()
            .and_then(|framework| framework.return_value.as_mut())
        {
            offset_members(value, offset);
        }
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
