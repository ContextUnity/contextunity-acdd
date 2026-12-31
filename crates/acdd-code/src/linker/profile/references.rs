//! Reference-resolution linker hooks: candidate selection, member lookup, and builtins.

use super::member_index::{LanguageMemberIndex, LanguageMemberResult};
use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::{context::LanguageContext, dependency_registry::DependencyRegistry};
use crate::linker::{model::types::BuiltinPropertyLookup, value_flow::types::TypeTarget};
use crate::models::interner::{LinkerInterner, SymbolId};
use crate::models::{Facts, Node, Reference};
use hashbrown::HashMap;

/// Language hooks for reference-phase resolution, member lookup, and builtin evidence.
/// Declarative SQLite prefilter for locating persisted types that may act as
/// structural contracts during incremental delta seeding.
pub(crate) struct StructuralContractPrefilter {
    pub(crate) node_kinds: &'static [crate::models::tags::NodeKind],
    /// Optional `shared_keys` token (indexed via `idx_shared_owners_key`) required
    /// in every file declaring a structural contract.
    pub(crate) ref_token: Option<&'static str>,
}

pub(crate) trait ReferenceLinker: Send + Sync {
    /// Normalizes a method's lexical owner scope for member lookup.
    fn member_owner_scope<'a>(&self, scope: &'a str) -> &'a str {
        scope
    }
    /// Whether a declaration may own language-specific associated members.
    fn associated_member_owner(&self, _node: &Node) -> bool {
        false
    }
    /// Resolves a member reached through an explicit constant address.
    fn explicit_constant_member<'a>(
        &self,
        _constant: &'a Node,
        _member: &str,
        _owner: &'a Node,
        _resolver: &dyn crate::linker::value_flow::SemanticResolver<'a>,
    ) -> Option<&'a Node> {
        None
    }
    /// Resolves a language-specific implementation source when applicable.
    fn implementation_source(
        &self,
        _input: crate::linker::profile::traits::ImplementationSource<'_, '_>,
    ) -> Option<(Option<String>, bool)> {
        None
    }
    /// Whether a macro reference may point to this candidate.
    fn macro_reference_candidate(&self, _owner: Option<&Node>, _candidate: &Node) -> bool {
        false
    }
    /// Records language-specific gaps after candidate selection.
    fn record_candidate_gaps(
        &self,
        _profile: &dyn LanguageProfile,
        _reference: &Reference,
        _candidates: &[&Node],
        _path: &str,
        _graph: &mut crate::models::compact_graph::CompactGraph,
    ) {
    }
    /// Whether a static receiver expression can target this declaration.
    fn admits_static_receiver_candidate(&self, _candidate: &Node, _expression: &str) -> bool {
        true
    }
    /// Whether references first resolve through property lookup.
    fn property_before_member(&self) -> bool {
        false
    }
    /// Whether an unresolved reference falls back to property lookup.
    fn property_after_unknown(&self, _profile: &dyn LanguageProfile) -> bool {
        false
    }
    /// Whether a reference is a component template member.
    fn is_component_template_member(
        &self,
        _reference: &Reference,
        _owner: Option<&Node>,
        _tail: &str,
    ) -> bool {
        false
    }
    /// Language-specific names for invoking class objects and instances.
    fn callable_members(&self) -> Option<(&'static str, &'static str)> {
        None
    }
    /// Coverage evidence for a typed callable binding.
    fn typed_callable_evidence(&self) -> &'static str {
        "invocation of a typed Callable binding"
    }

    /// Whether class objects use associated local-member lookup.
    fn class_type_uses_associated_lookup(&self) -> bool {
        false
    }

    fn normalize_builtin_receiver<'a>(&self, receiver: &'a str) -> &'a str {
        receiver
    }

    fn external_member_policy<'a>(
        &self,
        _owner: &Node,
        _module: &'a str,
        _line: usize,
        _member: &str,
    ) -> Option<LanguageMemberResult<'a>> {
        None
    }
    fn wrapper_value_member(&self, _wrapper: &str, _member: &str) -> bool {
        false
    }
    fn standard_external_member(&self, _module: &str, _member: &str) -> bool {
        false
    }
    fn implicit_receiver_evidence<'a>(
        &self,
        _first: &'a str,
        _tail: &'a str,
        _context: &LanguageContext,
        _path: &str,
        _signals: &crate::languages::manifests::semantic::FileActivationSignals,
    ) -> Option<(&'a str, String)> {
        None
    }
    fn is_implicit_self(&self, _first: &str) -> bool {
        false
    }
    fn builtin_property_chain(
        &self,
        _expression: &str,
        _profile: &dyn LanguageProfile,
        _path: &str,
        _context: &crate::linker::semantic_context::context::Context<'_>,
    ) -> bool {
        false
    }
    fn nullable_parameter_wrapper(
        &self,
        _profile: &dyn LanguageProfile,
        _annotation: &str,
        _node: &Node,
        _references: &[Reference],
        _external_line: &dyn Fn(&str, &Node) -> Option<usize>,
    ) -> bool {
        false
    }
    fn object_ownership<'a>(
        &self,
        _node: &Node,
        _flows: Option<&HashMap<SymbolId, &'a crate::semantic::typed_facts::FlowState>>,
        _interner: &LinkerInterner<'_>,
        _rules: &[crate::languages::manifests::syntax::SyntaxRule],
    ) -> Option<&'a crate::semantic::types::framework_facts::ObjectOwnershipFact> {
        None
    }
    fn lexical_this_calls<'a, 'b>(
        &self,
        _facts: &'a Facts,
        _references: &'b [Reference],
        _flows: Option<&HashMap<SymbolId, &'a crate::semantic::typed_facts::FlowState>>,
        _interner: &LinkerInterner<'_>,
        _rules: &[crate::languages::manifests::syntax::SyntaxRule],
    ) -> hashbrown::HashSet<(&'b str, usize, usize, &'b str)> {
        hashbrown::HashSet::new()
    }
    fn returned_object_field_writes<'a, 'b>(
        &self,
        _profile: &dyn LanguageProfile,
        _references: &'b [Reference],
        _by_id: &HashMap<SymbolId, &'a Node>,
        _interner: &LinkerInterner<'_>,
    ) -> hashbrown::HashSet<(&'a str, &'b str)> {
        hashbrown::HashSet::new()
    }
    fn reference_profile<'a>(
        &self,
        profile: &'a dyn LanguageProfile,
        _reference: &Reference,
        _by_id: &HashMap<SymbolId, &Node>,
        _interner: &LinkerInterner<'_>,
    ) -> &'a dyn LanguageProfile {
        profile
    }

    fn path_constructor_aliases<'a>(
        &self,
        _profile: &dyn LanguageProfile,
        _references: &'a [Reference],
        _by_id: &HashMap<SymbolId, &'a Node>,
        _interner: &LinkerInterner<'_>,
        _module: &'a str,
    ) -> HashMap<(&'a str, &'a str), &'a Reference> {
        HashMap::new()
    }
    fn dynamic_type_aliases<'a>(
        &self,
        _profile: &dyn LanguageProfile,
        _references: &'a [Reference],
        _by_id: &HashMap<SymbolId, &'a Node>,
        _interner: &LinkerInterner<'_>,
        _module: &'a str,
    ) -> HashMap<&'a str, hashbrown::HashSet<&'a str>> {
        HashMap::new()
    }

    /// Resolves language-specific property references before generic admission.
    fn property_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        false
    }

    /// Resolves language-specific references after generic admission.
    fn special_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        false
    }

    /// Declarative SQLite prefilter for structural-contract delta seeding.
    fn structural_contract_prefilter(&self) -> Option<StructuralContractPrefilter> {
        None
    }

    /// Returns whether `name` participates in structural contract matching.
    fn is_structural_member(&self, _name: &str) -> bool {
        true
    }

    /// Resolves whether `node` in `facts` is a structural contract.
    fn is_structural_contract(
        &self,
        _path: &str,
        _facts: &crate::models::Facts,
        _node: &crate::models::Node,
    ) -> bool {
        false
    }

    fn dynamic_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        false
    }

    fn early_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        false
    }

    fn template_tag_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
    ) -> bool {
        false
    }
    fn configured_template_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
        _context: &crate::languages::LanguageContext,
        _signals: &crate::languages::manifests::semantic::FileActivationSignals,
    ) -> bool {
        false
    }
    fn macro_callable_origin(
        &self,
        _reference: &crate::models::Reference,
        _context: &crate::languages::LanguageContext,
    ) -> Option<String> {
        None
    }
    fn builtin_this_member(
        &self,
        _phase: &crate::linker::profile::traits::ReferencePhase<'_, '_>,
        _expression: &str,
        _writes: &hashbrown::HashSet<(&str, &str)>,
    ) -> bool {
        false
    }
    fn lexical_this_member(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
        _expression: &str,
        _calls: &hashbrown::HashSet<(&str, usize, usize, &str)>,
    ) -> bool {
        false
    }
    fn object_reference(
        &self,
        _context: &mut crate::linker::profile::traits::ObjectReference<'_, '_, '_>,
    ) -> bool {
        false
    }
    fn component_slot_reference(
        &self,
        _context: &mut crate::linker::profile::traits::ComponentSlotReference<'_, '_>,
    ) -> bool {
        false
    }
    fn template_setup_binding<'a>(
        &self,
        _reference: &crate::models::Reference,
        _component: Option<&'a Node>,
    ) -> Option<&'a Node> {
        None
    }
    fn template_lexical_reference(
        &self,
        _phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>,
        _first: &str,
        _component: Option<&Node>,
    ) -> bool {
        false
    }

    fn allows_typed_member_read(&self, _known_receiver: bool) -> bool {
        false
    }
    fn supports_constant_receiver(&self) -> bool {
        false
    }
    fn chained_member_fallback(&self) -> bool {
        false
    }
    fn framework_magic_diagnostic(&self, _profile: &dyn LanguageProfile, _module: &str) -> bool {
        false
    }
    fn is_external_builtin_module(&self, _profile: &dyn LanguageProfile, _module: &str) -> bool {
        false
    }
    fn admits_lexical_candidate(&self, _node: &Node) -> bool {
        true
    }
    fn implicit_receiver_member<'a>(
        &self,
        _query: &mut crate::linker::profile::traits::ImplicitReceiver<'a, '_, '_>,
    ) -> Option<LanguageMemberResult<'a>> {
        None
    }
    fn computed_receiver<'a, 'b>(
        &self,
        _query: &mut crate::linker::profile::traits::DynamicReceiver<'a, 'b, '_>,
    ) -> (LanguageMemberResult<'b>, bool)
    where
        'a: 'b,
    {
        (LanguageMemberResult::Unknown, false)
    }

    /// Resolves template builtin evidence when this profile owns template syntax.
    fn template_builtin(
        &self,
        _expression: &str,
        _rules: &[&crate::languages::manifests::syntax::SyntaxRule],
    ) -> Option<String> {
        None
    }

    /// Resolves a platform builtin origin after configured rules are considered.
    fn platform_builtin_origin<'a>(
        &self,
        _profile: &dyn LanguageProfile,
        _first: &str,
        _configured: Option<&'a str>,
    ) -> Option<&'a str> {
        None
    }

    /// Origin of a language builtin callee.
    fn builtin_callee_origin(&self, _first: &str) -> Option<&'static str> {
        None
    }

    /// Reports an external annotation admitted by the language.
    fn external_annotation(
        &self,
        _profile: &dyn LanguageProfile,
        _head: &str,
        _path: &str,
        _dependencies: &DependencyRegistry,
    ) -> bool {
        false
    }

    /// Whether a constant can denote a callable value in this language.
    fn callable_constant(&self, _node: &Node) -> bool {
        false
    }

    /// Whether script-style optional chains and implicit receivers are supported.
    fn script_receiver_syntax(&self) -> bool {
        false
    }

    /// Default origin of builtins supplied by this language.
    fn builtin_origin(&self) -> Option<&'static str> {
        None
    }

    /// Whether a declaration denotes a variant whose result is its parent enum.
    fn returns_parent_enum(&self, _node: &Node) -> bool {
        false
    }

    /// Whether a member declaration is visible at a reference position.
    fn member_visible_at(&self, _node: &Node, _path: &str, _line: usize, _column: usize) -> bool {
        true
    }

    /// Whether a typed call-result reference can resolve as a computed member.
    fn admits_computed_reference(&self, _language: &str) -> bool {
        false
    }

    /// Whether shared class-member indexing applies to this language.
    fn uses_shared_class_members(&self) -> bool {
        true
    }

    /// Whether hierarchy manifest rules are used by this language.
    fn uses_hierarchy_rules(&self) -> bool {
        false
    }

    /// Resolves a member through this linker's opaque language-owned state.
    fn lookup_member<'a>(
        &self,
        indexes: &HashMap<&'static str, &'a (dyn LanguageMemberIndex + 'a)>,
        language_id: &str,
        receiver: &Node,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> LanguageMemberResult<'a> {
        indexes
            .get(language_id)
            .map_or(LanguageMemberResult::Unknown, |index| {
                index.lookup_member(receiver, member, associated, caller)
            })
    }

    fn lookup_builtin<'a>(
        &self,
        indexes: &HashMap<&'static str, &'a (dyn LanguageMemberIndex + 'a)>,
        language_id: &str,
        receiver: &str,
        member: &str,
        associated: bool,
        caller: &Node,
    ) -> LanguageMemberResult<'a> {
        indexes
            .get(language_id)
            .map_or(LanguageMemberResult::Unknown, |index| {
                index.lookup_builtin(receiver, member, associated, caller)
            })
    }

    /// Disambiguates candidate call/handler targets before language-specific gap diagnostics.
    fn filter_call_candidates(
        &self,
        _member_state: Option<&dyn LanguageMemberIndex>,
        _edge_kind: &str,
        _candidates: &mut Vec<&Node>,
    ) {
    }

    /// Reports whether a receiver member candidate is valid when invoked dynamically.
    fn admits_dynamic_member(
        &self,
        _member_state: Option<&dyn LanguageMemberIndex>,
        _dynamic: bool,
        _node: &Node,
    ) -> bool {
        true
    }

    /// Resolves a builtin receiver property type when supported by the language's semantic context.
    fn resolve_builtin_property<'a>(
        &self,
        _path: &str,
        _receiver_name: &str,
        _field: &str,
        _semantic_context: &dyn BuiltinPropertyLookup,
    ) -> Option<TypeTarget<'a>> {
        None
    }

    /// Classifies builtin receiver origin tags for resolved builtin member references.
    fn builtin_member_origin(
        &self,
        _receiver: &TypeTarget<'_>,
        default_origin: Option<&'static str>,
        _computed_call: bool,
    ) -> Option<&'static str> {
        default_origin
    }

    /// Reports whether a receiver name is valid for its owning declaration.
    fn resolve_receiver(&self, profile: &dyn LanguageProfile, name: &str, owner: &Node) -> bool {
        profile.receiver(name, owner)
    }
    fn symbol_visible(&self, _owner: &Node, _candidate: &Node) -> Option<bool> {
        None
    }
    fn admits_classified_node(&self, _node: &Node) -> bool {
        true
    }
    fn is_constructor_symbol(&self, _node: &Node) -> bool {
        false
    }
    fn admits_component_template_field(&self, _receiver: &Node) -> bool {
        false
    }
    fn is_dynamic_type_alias(&self, _module: &str, _expression: &str) -> bool {
        false
    }
    fn disambiguate_candidates(&self, _candidates: &mut Vec<&Node>) {}
    fn receiver_requires_static(&self) -> bool {
        false
    }
    fn is_local_unverified_request(
        &self,
        _node: &Node,
        _flow: &crate::semantic::types::model::ValueFlowFacts,
        _path: &str,
        _dependencies: &DependencyRegistry,
    ) -> bool {
        false
    }
    fn strips_component_macro_raw_details(&self, _node: &Node) -> bool {
        false
    }
    fn prefers_construct_contract(&self) -> bool {
        false
    }
    fn enforces_local_contract_position(&self) -> bool {
        false
    }
}
