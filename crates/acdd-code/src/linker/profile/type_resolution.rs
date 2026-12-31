//! Semantic-context linker hooks for type, annotation, and symbol resolution.

use crate::languages::profile::language_profile::LanguageProfile;
use crate::languages::{dependency_registry::DependencyRegistry, types::ParameterAnnotation};
use crate::linker::value_flow::types::{SemanticResolver, TypeTarget};
use crate::models::{Node, Reference};
use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};
use hashbrown::HashMap;

/// Language hooks for type targets, annotations, and scoped symbol resolution.
pub(crate) trait TypeLinker: Send + Sync {
    /// Whether collection flow facts are admitted for this language.
    fn supports_collection_facts(&self) -> bool {
        false
    }

    /// Whether an owner's async return participates in value flow.
    fn supports_async_return(&self, _owner: &Node) -> bool {
        false
    }
    fn resolve_applied_type<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _owner: &'a Node,
        _application: (&str, &[crate::semantic::types::primitives::TypeExpr]),
        _nominal: &crate::linker::value_flow::Symbol<'a>,
        _at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn admits_type_payload<'a>(
        &self,
        _owner: &Node,
        _wrapper: &TypeTarget<'a>,
        _count: usize,
    ) -> bool {
        false
    }
    fn external_generic_base(
        &self,
        _module: &str,
        _base: &str,
        _profile: &dyn LanguageProfile,
    ) -> bool {
        false
    }
    fn external_factory_result<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _owner: &'a Node,
        _callee: &str,
        _at: crate::semantic::types::primitives::SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn receiver_access(&self, _owner: &Node, _head: &str) -> Option<(bool, bool)> {
        None
    }
    fn special_property_lookup<'s, 'a>(
        &self,
        _context: &'s crate::linker::semantic_context::context::Context<'a>,
        _receiver: &'s TypeTarget<'a>,
        _member: &str,
        _caller: &'a Node,
    ) -> Option<crate::linker::semantic_context::context::Member<'s>> {
        None
    }
    fn special_member_result<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _receiver: &TypeTarget<'a>,
        _member: &str,
        _owner: &'a Node,
    ) -> Option<Option<TypeTarget<'a>>> {
        None
    }
    fn member_receiver<'b, 'a>(
        &self,
        _receiver: &'b TypeTarget<'a>,
        _member: &str,
    ) -> Option<Option<&'b TypeTarget<'a>>> {
        None
    }
    fn imported_member_path<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _owner: &'a Node,
        _targets: &[&'a Node],
        _member: &str,
        _role: crate::linker::value_flow::SymbolRole,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        None
    }
    fn external_symbol<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _owner: &'a Node,
        _name: &str,
        _role: crate::linker::value_flow::SymbolRole,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        None
    }
    fn special_symbol<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _owner: &'a Node,
        _name: &str,
        _at: crate::semantic::types::primitives::SourcePosition,
        _role: crate::linker::value_flow::SymbolRole,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        None
    }
    fn special_named_return<'a>(
        &self,
        _name: &str,
        _import_line: usize,
        _in_hierarchy: &dyn Fn() -> bool,
    ) -> Option<Option<TypeTarget<'a>>> {
        None
    }
    fn special_member_lookup<'s, 'a>(
        &self,
        _context: &'s crate::linker::semantic_context::context::Context<'a>,
        _receiver: &'s TypeTarget<'a>,
        _member: &str,
        _caller: &'a Node,
        _associated: bool,
    ) -> Option<crate::linker::semantic_context::context::Member<'s>> {
        None
    }
    fn classic_global_scope(&self, _node: &Node) -> bool {
        false
    }
    fn tracks_factory_results(&self) -> bool {
        false
    }
    fn lexical_receiver_field(&self, _owner: &Node, _receiver: &str) -> bool {
        false
    }
    fn value_shadows_role(
        &self,
        _name: &str,
        _role: crate::linker::value_flow::SymbolRole,
    ) -> bool {
        true
    }
    fn lexical_binding_active(
        &self,
        _reference: &Reference,
        _binding_owner: &Node,
        _flow: Option<&crate::semantic::typed_facts::FlowState>,
        _first: &str,
    ) -> bool {
        true
    }
    fn resolve_super_member<'a>(
        &self,
        _context: &crate::linker::semantic_context::context::Context<'a>,
        _owner: &Node,
        _member: &str,
    ) -> crate::linker::value_flow::Symbol<'a> {
        crate::linker::value_flow::Symbol::Unknown
    }
    fn inherits_scope(&self, _node: &Node, _parent: &Node) -> bool {
        true
    }
    fn scoped_binding_restores(&self) -> bool {
        true
    }
    fn receiver_symbol<'a>(
        &self,
        _lookup: &crate::linker::semantic_context::context::LanguageMemberLookup<'_, 'a>,
        _owner: &'a Node,
        _name: &str,
        _resolve_type: &mut dyn FnMut(&str) -> crate::linker::value_flow::Symbol<'a>,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        None
    }
    fn builtin_type_symbol(
        &self,
        _owner: &Node,
        _profile: &dyn LanguageProfile,
        _name: &str,
        _role: crate::linker::value_flow::SymbolRole,
    ) -> bool {
        false
    }
    fn external_import_type<'a>(
        &self,
        _owner: &Node,
        _module: &str,
        _reference: &Reference,
        _names: (&str, &str),
        _role: crate::linker::value_flow::SymbolRole,
        _line: usize,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        None
    }
    fn builtin_type_members(&self) -> bool {
        false
    }
    fn checks_annotation_binding_shadowing(&self) -> bool {
        true
    }
    fn module_shadows_annotation(&self) -> bool {
        false
    }
    fn is_dynamic_typing_annotation(
        &self,
        _head: &str,
        _member: &str,
        _owner: &Node,
        _aliases: &HashMap<&str, HashMap<&str, Vec<&Node>>>,
        _dynamic_aliases: &HashMap<&str, hashbrown::HashSet<&str>>,
    ) -> bool {
        false
    }
    fn admits_external_generic_annotation(
        &self,
        _profile: Option<&dyn LanguageProfile>,
        _annotation: &crate::semantic::types::primitives::TypeExpr,
        _head: &str,
        _module: &str,
    ) -> bool {
        true
    }
    fn external_parameter_annotation<'a>(
        &self,
        _profile: Option<&dyn LanguageProfile>,
        _annotation: &ParameterAnnotation<'a, '_>,
        _path: &str,
        _dependencies: &DependencyRegistry,
    ) -> Option<crate::linker::model::types::ReceiverType<'a>> {
        None
    }
    fn normalize_dom_receiver<'a>(&self, receiver: &'a str) -> &'a str {
        receiver
    }
    fn dom_property_type(&self, _receiver: &str, _member: &str) -> Option<&'static str> {
        None
    }
    fn prepare_semantic_context<'a>(
        &self,
        _context: &mut crate::linker::semantic_context::context::Context<'a>,
        _prep: &crate::linker::profile::traits::SemanticContextPrep<'a>,
    ) {
    }
    fn collects_argument_factory_rules(&self, _language_id: &str) -> bool {
        false
    }
    fn resolve_special_type_expr<'a>(
        &self,
        _owner: &'a Node,
        _expression: &crate::semantic::types::primitives::TypeExpr,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
        _limits: crate::linker::value_flow::SemanticLimits,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn special_type_alias_target<'a>(
        &self,
        _node: &'a Node,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        None
    }
    fn stored_type_expr(&self, _annotation: &TypeAnnotation) -> Option<TypeExpr> {
        None
    }
    fn setup_scope_complete(&self, _owner: &Node, _parent_is_module: bool) -> bool {
        false
    }
    fn constructor_symbol<'a>(
        &self,
        _owner: &'a Node,
        _expression: &str,
        _at: crate::semantic::types::primitives::SourcePosition,
        _resolver: &dyn SemanticResolver<'a>,
    ) -> Option<crate::linker::value_flow::Symbol<'a>> {
        None
    }
    fn collects_flow_bindings(&self, _node: &Node) -> bool {
        false
    }
}
