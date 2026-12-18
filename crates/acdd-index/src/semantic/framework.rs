//! Framework and projection facts stored with a value-flow scope.

use super::types::framework_facts::{
    AnnotationReferenceFact, ComponentConfigurationFact, ComponentMacroFact, EndpointRequestFact,
    ExtractionRuleOrigin, FactoryResultFact, NamedBindingFact, ObjectOwnershipFact,
    SymbolAttachmentFact, TemplateContextFact, TypeOnlyImportFact, VueSlotFact,
};
use super::types::model::{
    CallableSignature, CollectionElementFact, FrameworkFact, FrameworkScopeFacts, ValueExpr,
};
use super::types::primitives::{bounded_projection_vector, SourcePosition, TypeExpr};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize, Serializer};

macro_rules! framework_fact_from {
    ($($variant:ident($fact:ty)),+ $(,)?) => {
        $(impl From<$fact> for FrameworkFact {
            fn from(fact: $fact) -> Self {
                Self::$variant(fact)
            }
        })+
    };
}

framework_fact_from!(
    SymbolAttachment(SymbolAttachmentFact),
    FactoryResult(FactoryResultFact),
    NamedBinding(NamedBindingFact),
    EndpointRequest(EndpointRequestFact),
    ComponentConfiguration(ComponentConfigurationFact),
    RuleOrigin(ExtractionRuleOrigin),
    ComponentMacro(ComponentMacroFact),
    CollectionElement(CollectionElementFact),
    VueSlot(VueSlotFact),
    TemplateContext(TemplateContextFact),
    TypeOnlyImport(TypeOnlyImportFact),
    AnnotationReference(AnnotationReferenceFact),
);

impl FrameworkFact {
    fn symbol_attachment(&self) -> Option<&SymbolAttachmentFact> {
        if let Self::SymbolAttachment(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn symbol_attachment_mut(&mut self) -> Option<&mut SymbolAttachmentFact> {
        if let Self::SymbolAttachment(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn factory_result(&self) -> Option<&FactoryResultFact> {
        if let Self::FactoryResult(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn named_binding(&self) -> Option<&NamedBindingFact> {
        if let Self::NamedBinding(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn named_binding_mut(&mut self) -> Option<&mut NamedBindingFact> {
        if let Self::NamedBinding(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn endpoint_request(&self) -> Option<&EndpointRequestFact> {
        if let Self::EndpointRequest(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn component_configuration(&self) -> Option<&ComponentConfigurationFact> {
        if let Self::ComponentConfiguration(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn rule_origin(&self) -> Option<&ExtractionRuleOrigin> {
        if let Self::RuleOrigin(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn component_macro(&self) -> Option<&ComponentMacroFact> {
        if let Self::ComponentMacro(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn collection_element(&self) -> Option<&CollectionElementFact> {
        if let Self::CollectionElement(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn vue_slot(&self) -> Option<&VueSlotFact> {
        if let Self::VueSlot(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn template_context(&self) -> Option<&TemplateContextFact> {
        if let Self::TemplateContext(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn type_only_import(&self) -> Option<&TypeOnlyImportFact> {
        if let Self::TypeOnlyImport(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
    fn annotation_reference(&self) -> Option<&AnnotationReferenceFact> {
        if let Self::AnnotationReference(fact) = self {
            Some(fact)
        } else {
            None
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FrameworkScopeFactsInput {
    object_ownership: Option<ObjectOwnershipFact>,
    fact_limit_exceeded: bool,
    async_return_type: Option<TypeExpr>,
    return_value: Option<ValueExpr>,
    return_position: Option<SourcePosition>,
    alias_type: Option<TypeExpr>,
    callable_signature: Option<CallableSignature>,
    #[serde(deserialize_with = "bounded_projection_vector")]
    symbol_attachments: Vec<SymbolAttachmentFact>,
    #[serde(deserialize_with = "bounded_projection_vector")]
    factory_results: Vec<FactoryResultFact>,
    #[serde(deserialize_with = "bounded_projection_vector")]
    named_bindings: Vec<NamedBindingFact>,
    #[serde(deserialize_with = "bounded_projection_vector")]
    endpoint_requests: Vec<EndpointRequestFact>,
    component_configurations: Vec<ComponentConfigurationFact>,
    rule_origins: Vec<ExtractionRuleOrigin>,
    component_macros: Vec<ComponentMacroFact>,
    collection_elements: Vec<CollectionElementFact>,
    vue_slots: Vec<VueSlotFact>,
    template_contexts: Vec<TemplateContextFact>,
    type_only_imports: Vec<TypeOnlyImportFact>,
    annotation_references: Vec<AnnotationReferenceFact>,
}

impl<'de> Deserialize<'de> for FrameworkScopeFacts {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = FrameworkScopeFactsInput::deserialize(deserializer)?;
        let fact_count = input
            .symbol_attachments
            .len()
            .saturating_add(input.factory_results.len())
            .saturating_add(input.named_bindings.len())
            .saturating_add(input.endpoint_requests.len())
            .saturating_add(input.component_configurations.len())
            .saturating_add(input.rule_origins.len())
            .saturating_add(input.component_macros.len())
            .saturating_add(input.collection_elements.len())
            .saturating_add(input.vue_slots.len())
            .saturating_add(input.template_contexts.len())
            .saturating_add(input.type_only_imports.len())
            .saturating_add(input.annotation_references.len());
        let mut facts = Vec::with_capacity(fact_count);
        facts.extend(
            input
                .symbol_attachments
                .into_iter()
                .map(FrameworkFact::SymbolAttachment),
        );
        facts.extend(
            input
                .factory_results
                .into_iter()
                .map(FrameworkFact::FactoryResult),
        );
        facts.extend(
            input
                .named_bindings
                .into_iter()
                .map(FrameworkFact::NamedBinding),
        );
        facts.extend(
            input
                .endpoint_requests
                .into_iter()
                .map(FrameworkFact::EndpointRequest),
        );
        facts.extend(
            input
                .component_configurations
                .into_iter()
                .map(FrameworkFact::ComponentConfiguration),
        );
        facts.extend(
            input
                .rule_origins
                .into_iter()
                .map(FrameworkFact::RuleOrigin),
        );
        facts.extend(
            input
                .component_macros
                .into_iter()
                .map(FrameworkFact::ComponentMacro),
        );
        facts.extend(
            input
                .collection_elements
                .into_iter()
                .map(FrameworkFact::CollectionElement),
        );
        facts.extend(input.vue_slots.into_iter().map(FrameworkFact::VueSlot));
        facts.extend(
            input
                .template_contexts
                .into_iter()
                .map(FrameworkFact::TemplateContext),
        );
        facts.extend(
            input
                .type_only_imports
                .into_iter()
                .map(FrameworkFact::TypeOnlyImport),
        );
        facts.extend(
            input
                .annotation_references
                .into_iter()
                .map(FrameworkFact::AnnotationReference),
        );
        Ok(Self {
            object_ownership: input.object_ownership,
            fact_limit_exceeded: input.fact_limit_exceeded,
            async_return_type: input.async_return_type,
            return_value: input.return_value,
            return_position: input.return_position,
            alias_type: input.alias_type,
            callable_signature: input.callable_signature,
            facts,
        })
    }
}

struct FrameworkFactList<'a, T> {
    facts: &'a [FrameworkFact],
    project: for<'fact> fn(&'fact FrameworkFact) -> Option<&'fact T>,
    count: usize,
}

impl<'a, T> FrameworkFactList<'a, T> {
    fn new(
        facts: &'a [FrameworkFact],
        project: for<'fact> fn(&'fact FrameworkFact) -> Option<&'fact T>,
    ) -> Self {
        let count = facts.iter().filter_map(project).count();
        Self {
            facts,
            project,
            count,
        }
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }
}

impl<T: Serialize> Serialize for FrameworkFactList<'_, T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.count))?;
        for fact in self.facts {
            if let Some(value) = (self.project)(fact) {
                sequence.serialize_element(value)?;
            }
        }
        sequence.end()
    }
}

#[derive(Serialize)]
pub struct FrameworkFactCollectionsDto<'a> {
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    symbol_attachments: FrameworkFactList<'a, SymbolAttachmentFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    factory_results: FrameworkFactList<'a, FactoryResultFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    named_bindings: FrameworkFactList<'a, NamedBindingFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    endpoint_requests: FrameworkFactList<'a, EndpointRequestFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    component_configurations: FrameworkFactList<'a, ComponentConfigurationFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    rule_origins: FrameworkFactList<'a, ExtractionRuleOrigin>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    component_macros: FrameworkFactList<'a, ComponentMacroFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    collection_elements: FrameworkFactList<'a, CollectionElementFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    vue_slots: FrameworkFactList<'a, VueSlotFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    template_contexts: FrameworkFactList<'a, TemplateContextFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    type_only_imports: FrameworkFactList<'a, TypeOnlyImportFact>,
    #[serde(skip_serializing_if = "FrameworkFactList::is_empty")]
    annotation_references: FrameworkFactList<'a, AnnotationReferenceFact>,
}

impl<'a> From<&'a FrameworkScopeFacts> for FrameworkFactCollectionsDto<'a> {
    fn from(facts: &'a FrameworkScopeFacts) -> Self {
        let tagged = &facts.facts;
        Self {
            symbol_attachments: FrameworkFactList::new(tagged, FrameworkFact::symbol_attachment),
            factory_results: FrameworkFactList::new(tagged, FrameworkFact::factory_result),
            named_bindings: FrameworkFactList::new(tagged, FrameworkFact::named_binding),
            endpoint_requests: FrameworkFactList::new(tagged, FrameworkFact::endpoint_request),
            component_configurations: FrameworkFactList::new(
                tagged,
                FrameworkFact::component_configuration,
            ),
            rule_origins: FrameworkFactList::new(tagged, FrameworkFact::rule_origin),
            component_macros: FrameworkFactList::new(tagged, FrameworkFact::component_macro),
            collection_elements: FrameworkFactList::new(tagged, FrameworkFact::collection_element),
            vue_slots: FrameworkFactList::new(tagged, FrameworkFact::vue_slot),
            template_contexts: FrameworkFactList::new(tagged, FrameworkFact::template_context),
            type_only_imports: FrameworkFactList::new(tagged, FrameworkFact::type_only_import),
            annotation_references: FrameworkFactList::new(
                tagged,
                FrameworkFact::annotation_reference,
            ),
        }
    }
}

#[derive(Serialize)]
struct FrameworkScopeFactsDto<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    object_ownership: Option<&'a ObjectOwnershipFact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fact_limit_exceeded: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    async_return_type: Option<&'a TypeExpr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    return_value: Option<&'a ValueExpr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    return_position: Option<&'a SourcePosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alias_type: Option<&'a TypeExpr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    callable_signature: Option<&'a CallableSignature>,
    #[serde(flatten)]
    facts: FrameworkFactCollectionsDto<'a>,
}

impl<'a> From<&'a FrameworkScopeFacts> for FrameworkScopeFactsDto<'a> {
    fn from(facts: &'a FrameworkScopeFacts) -> Self {
        Self {
            object_ownership: facts.object_ownership.as_ref(),
            fact_limit_exceeded: facts.fact_limit_exceeded.then_some(true),
            async_return_type: facts.async_return_type.as_ref(),
            return_value: facts.return_value.as_ref(),
            return_position: facts.return_position.as_ref(),
            alias_type: facts.alias_type.as_ref(),
            callable_signature: facts.callable_signature.as_ref(),
            facts: FrameworkFactCollectionsDto::from(facts),
        }
    }
}

impl Serialize for FrameworkScopeFacts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        FrameworkScopeFactsDto::from(self).serialize(serializer)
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
        let offset_position = |position: &mut SourcePosition| {
            position.line = position.line.saturating_add(offset);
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

impl PartialEq for FrameworkScopeFacts {
    fn eq(&self, other: &Self) -> bool {
        self.object_ownership == other.object_ownership
            && self.fact_limit_exceeded == other.fact_limit_exceeded
            && self.async_return_type == other.async_return_type
            && self.return_value == other.return_value
            && self.return_position == other.return_position
            && self.alias_type == other.alias_type
            && self.callable_signature == other.callable_signature
            && self.symbol_attachments().eq(other.symbol_attachments())
            && self.factory_results().eq(other.factory_results())
            && self.named_bindings().eq(other.named_bindings())
            && self.endpoint_requests().eq(other.endpoint_requests())
            && self
                .component_configurations()
                .eq(other.component_configurations())
            && self.rule_origins().eq(other.rule_origins())
            && self.component_macros().eq(other.component_macros())
            && self.collection_elements().eq(other.collection_elements())
            && self.vue_slots().eq(other.vue_slots())
            && self.template_contexts().eq(other.template_contexts())
            && self.type_only_imports().eq(other.type_only_imports())
            && self
                .annotation_references()
                .eq(other.annotation_references())
    }
}

impl Eq for FrameworkScopeFacts {}
