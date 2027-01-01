//! Read-only lookup and call-resolution helpers on [`ValueFlowIndex`], and rebinding target identity.

use super::types::{
    same_target, Binding, BindingEvent, BindingList, CollectionElements, ComputedKey, ReadTrace,
    Scope, SemanticLimits, SemanticResolver, Symbol, SymbolRole, TypeTarget, ValueFlowLookup,
};
use crate::linker::profile::ProfileLinker;
use crate::models::{Node, Reference};
use crate::semantic::types::primitives::TypeMarker;
use crate::semantic::types::primitives::{SourcePosition, TypeExpr};
use hashbrown::HashMap;
use std::borrow::Cow;
use std::sync::Arc;

/// Per-file summary of inferred variable bindings, field types, and return targets.
pub struct ValueFlowIndex<'a> {
    pub(super) scopes: HashMap<&'a str, Scope<'a>>,
    pub(super) returns: HashMap<&'a str, TypeTarget<'a>>,
    pub(super) async_returns: HashMap<&'a str, TypeTarget<'a>>,
    pub(super) return_collection_elements: HashMap<&'a str, TypeTarget<'a>>,
    pub(super) async_return_collection_elements: HashMap<&'a str, TypeTarget<'a>>,
    pub(super) fields: HashMap<&'a str, HashMap<String, TypeTarget<'a>>>,
    pub(super) component_slots: HashMap<&'a str, HashMap<(String, String), TypeTarget<'a>>>,
    pub(super) local_types: HashMap<&'a str, TypeTarget<'a>>,
    pub(super) computed: HashMap<(&'a str, SourcePosition, &'a str, &'a str), TypeTarget<'a>>,
    pub(super) collection_elements: CollectionElements<'a>,
    pub(super) unknown: TypeTarget<'a>,
    pub(super) ambiguous: TypeTarget<'a>,
    pub(super) limits: SemanticLimits,
    /// Guard narrowings per scope. They declare nothing: outside their range, and after a
    /// write to the name, lookups behave as if they were absent.
    pub(super) proofs: HashMap<&'a str, HashMap<&'a str, Vec<GuardProof<'a>>>>,
}

/// The type a guard call proves for a name between `position` and `until`.
#[derive(Clone)]
pub(super) struct GuardProof<'a> {
    pub(super) position: SourcePosition,
    pub(super) until: SourcePosition,
    pub(super) target: TypeTarget<'a>,
}

/// Pending intra-file binding, proof, and collection-element writes accumulated during one
/// parallel wave so bindings within an owner (and same-file nested scopes) see prior writes
/// sequentially while cross-file waves remain isolated and deterministic.
#[derive(Default)]
pub(super) struct LocalScopeOverlay<'a> {
    pub(super) scopes: HashMap<&'a str, Scope<'a>>,
    pub(super) proofs: HashMap<&'a str, HashMap<&'a str, Vec<GuardProof<'a>>>>,
    pub(super) collection_elements: CollectionElements<'a>,
}

impl<'a> LocalScopeOverlay<'a> {
    pub(super) fn scope_mut(&mut self, base: &ValueFlowIndex<'a>, id: &'a str) -> &mut Scope<'a> {
        self.scopes
            .entry(id)
            .or_insert_with(|| base.scopes[id].clone())
    }

    pub(super) fn record_proof(&mut self, owner_id: &'a str, name: &'a str, proof: GuardProof<'a>) {
        self.proofs
            .entry(owner_id)
            .or_default()
            .entry(name)
            .or_default()
            .push(proof);
    }

    pub(super) fn record_collection_element(
        &mut self,
        base: &ValueFlowIndex<'a>,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        element: TypeTarget<'a>,
    ) -> bool {
        let has_at = |map: &CollectionElements<'a>| {
            map.get(owner.id.as_str())
                .and_then(|names| names.get(binding.name))
                .is_some_and(|els| els.iter().any(|(pos, _)| *pos == binding.position))
        };
        if has_at(&base.collection_elements) || has_at(&self.collection_elements) {
            return false;
        }
        self.collection_elements
            .entry(owner.id.as_str())
            .or_default()
            .entry(binding.name.to_owned())
            .or_default()
            .push((binding.position, element));
        true
    }
}

/// Shared frozen index paired with a worker-local pending overlay for one file group.
pub(super) struct WaveOverlay<'a> {
    pub(super) base: Arc<ValueFlowIndex<'a>>,
    pub(super) local: LocalScopeOverlay<'a>,
}

impl<'a> WaveOverlay<'a> {
    pub(super) fn new(base: Arc<ValueFlowIndex<'a>>) -> Self {
        Self {
            base,
            local: LocalScopeOverlay::default(),
        }
    }
}

/// Unified read access over either a sealed [`ValueFlowIndex`] or a [`WaveOverlay`].
pub(super) trait IndexAccess<'a>: ValueFlowLookup<'a> {
    fn as_lookup(&self) -> &(dyn ValueFlowLookup<'a> + 'a);
    fn base(&self) -> &ValueFlowIndex<'a>;
    fn scope_entry(&self, id: &str) -> Option<(&'a str, &Scope<'a>)>;
    fn scope(&self, id: &str) -> Option<&Scope<'a>>;
    fn proofs_for(&self, id: &str, name: &str) -> Option<&[GuardProof<'a>]>;
    fn collection_element_at(
        &self,
        id: &str,
        name: &str,
        position: SourcePosition,
    ) -> Option<TypeTarget<'a>>;
}

fn find_collection_element<'a>(
    map: &CollectionElements<'a>,
    id: &str,
    name: &str,
    position: SourcePosition,
) -> Option<TypeTarget<'a>> {
    map.get(id)
        .and_then(|names| names.get(name))
        .and_then(|elements| elements.iter().rfind(|(pos, _)| *pos == position))
        .map(|(_, element)| element.clone())
}

impl<'a> IndexAccess<'a> for ValueFlowIndex<'a> {
    fn as_lookup(&self) -> &(dyn ValueFlowLookup<'a> + 'a) {
        self
    }
    fn base(&self) -> &ValueFlowIndex<'a> {
        self
    }
    fn scope_entry(&self, id: &str) -> Option<(&'a str, &Scope<'a>)> {
        self.scopes.get_key_value(id).map(|(k, v)| (*k, v))
    }
    fn scope(&self, id: &str) -> Option<&Scope<'a>> {
        self.scopes.get(id)
    }
    fn proofs_for(&self, id: &str, name: &str) -> Option<&[GuardProof<'a>]> {
        self.proofs
            .get(id)
            .and_then(|names| names.get(name))
            .map(Vec::as_slice)
    }
    fn collection_element_at(
        &self,
        id: &str,
        name: &str,
        position: SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        find_collection_element(&self.collection_elements, id, name, position)
    }
}

impl<'a> IndexAccess<'a> for WaveOverlay<'a> {
    fn as_lookup(&self) -> &(dyn ValueFlowLookup<'a> + 'a) {
        self
    }
    fn base(&self) -> &ValueFlowIndex<'a> {
        &self.base
    }
    fn scope_entry(&self, id: &str) -> Option<(&'a str, &Scope<'a>)> {
        let (&key, base_scope) = self.base.scopes.get_key_value(id)?;
        Some((key, self.local.scopes.get(key).unwrap_or(base_scope)))
    }
    fn scope(&self, id: &str) -> Option<&Scope<'a>> {
        self.local
            .scopes
            .get(id)
            .or_else(|| self.base.scopes.get(id))
    }
    fn proofs_for(&self, id: &str, name: &str) -> Option<&[GuardProof<'a>]> {
        self.local
            .proofs
            .get(id)
            .and_then(|names| names.get(name))
            .or_else(|| self.base.proofs.get(id).and_then(|names| names.get(name)))
            .map(Vec::as_slice)
    }
    fn collection_element_at(
        &self,
        id: &str,
        name: &str,
        position: SourcePosition,
    ) -> Option<TypeTarget<'a>> {
        find_collection_element(&self.local.collection_elements, id, name, position)
            .or_else(|| find_collection_element(&self.base.collection_elements, id, name, position))
    }
}

impl<'a> ValueFlowIndex<'a> {
    /// Empty index sized for `capacity` scopes under `limits`.
    pub(super) fn new_empty(capacity: usize, limits: SemanticLimits) -> Self {
        Self {
            scopes: HashMap::with_capacity(capacity),
            returns: HashMap::with_capacity(capacity),
            async_returns: HashMap::new(),
            return_collection_elements: HashMap::new(),
            async_return_collection_elements: HashMap::new(),
            fields: HashMap::new(),
            component_slots: HashMap::new(),
            local_types: HashMap::with_capacity(capacity),
            computed: HashMap::new(),
            collection_elements: HashMap::new(),
            unknown: TypeTarget::Unknown,
            ambiguous: TypeTarget::Ambiguous,
            limits,
            proofs: HashMap::new(),
        }
    }

    /// Returns the declaration bound to `name` when `target` is an inline object literal.
    pub fn object_member(target: &TypeTarget<'a>, name: &str) -> Option<&'a Node> {
        match target {
            TypeTarget::Object(members) => members.get(name).copied(),
            _ => None,
        }
    }

    pub(in crate::linker) fn constant_type(&self, node: &Node) -> Option<&TypeTarget<'a>> {
        (node.kind == crate::models::tags::NodeKind::Constant)
            .then(|| self.returns.get(node.id.as_str()))
            .flatten()
    }
}

impl<'a> ValueFlowIndex<'a> {
    pub(in crate::linker) fn async_return_type(&self, node: &Node) -> Option<&TypeTarget<'a>> {
        self.async_returns.get(node.id.as_str())
    }

    /// Resolves the reaching type bound to `name` in `owner` at source position `at`, recording reads on `trace`.
    pub fn lookup(
        &self,
        owner: &Node,
        name: &str,
        at: SourcePosition,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        (self as &dyn IndexAccess<'a>).lookup_in(owner, name, at, trace, true)
    }

    /// Returns the inferred return type recorded for `callable`, recording the read on `trace`.
    pub fn return_type(
        &self,
        callable: &Node,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        self.returns
            .get_key_value(callable.id.as_str())
            .map(|(id, target)| {
                if let Some(trace) = trace {
                    trace.returned(id);
                }
                target
            })
    }

    /// Returns the precomputed receiver type recorded for call `reference`.
    pub fn computed_receiver(&self, reference: &Reference) -> Option<&TypeTarget<'a>> {
        self.computed.get(&ComputedKey {
            expression: reference.expression.as_str(),
            kind: reference.kind.as_str(),
            source: reference.source.as_str(),
            position: reference.position(),
        })
    }

    /// Returns a component slot prop type declared in the exact provider module.
    pub fn component_slot_type(
        &self,
        module: &Node,
        slot: &str,
        binding: &str,
    ) -> Option<&TypeTarget<'a>> {
        self.component_slots
            .get(module.id.as_str())
            .and_then(|slots| slots.get(&(slot.to_owned(), binding.to_owned())))
    }

    /// Returns the inferred field type for `name` on declaration `class`, recording the read on `trace`.
    pub fn field_type(
        &self,
        class: &Node,
        name: &str,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        if let Some(trace) = trace {
            trace.fields();
        }
        self.fields
            .get(class.id.as_str())
            .and_then(|fields| fields.get(name))
    }

    /// Reads only an already reduced, lexically established external callable.
    pub fn configured_callable(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
    ) -> Option<String> {
        let TypeTarget::ExternalCallable {
            result,
            owner: established,
            position,
            member,
        } = self.lookup(owner, expression, at, None)?
        else {
            return None;
        };
        Some(format!(
            "{}; callable:{}; binding:{}:{}:{}",
            result.evidence, member, established, position.line, position.column
        ))
    }

    pub(in crate::linker) fn type_of_expression_tracked(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        (self as &dyn IndexAccess<'a>)
            .type_of_expression_tracked_in(owner, expression, at, resolver, trace)
    }
}

impl<'a> dyn IndexAccess<'a> + 'a {
    /// The latest guard proof of `name` in scope `id` that no later write has ended. A captured
    /// proof ends with any later write, since the closure may run after it.
    fn proven(
        &self,
        id: &str,
        name: &str,
        at: SourcePosition,
        is_parent: bool,
    ) -> Option<&TypeTarget<'a>> {
        let proof = self
            .proofs_for(id, name)?
            .iter()
            .rev()
            .find(|proof| proof.position < at && at < proof.until)?;
        let ended = self
            .scope(id)
            .and_then(|scope| scope.bindings.get(name))
            .is_some_and(|writes| {
                writes.iter().any(|write| {
                    write.position > proof.position && (is_parent || write.position < at)
                })
            });
        (!ended).then_some(&proof.target)
    }

    pub(super) fn lookup_in(
        &self,
        owner: &Node,
        name: &str,
        at: SourcePosition,
        trace: Option<&ReadTrace<'a, '_>>,
        with_proofs: bool,
    ) -> Option<&TypeTarget<'a>> {
        let (id, scope) = self.scope_entry(owner.id.as_str())?;
        for (is_parent, id) in
            std::iter::once((false, id)).chain(scope.parents.iter().map(|id| (true, *id)))
        {
            let scope = self.scope(id)?;
            if scope.invalid {
                return Some(&self.base().unknown);
            }
            let proof = self.proven(id, name, at, is_parent);
            if let Some(target) = proof.filter(|_| with_proofs) {
                if let Some(trace) = trace {
                    trace.scope(id);
                }
                return Some(target);
            }
            if let Some(writes) = scope.bindings.get(name) {
                return Some(self.captured(owner, (id, is_parent), writes, at, trace));
            }
        }
        None
    }

    /// The value `owner` reads from the writes of scope `id`, its own or an enclosing one.
    fn captured<'s>(
        &'s self,
        owner: &Node,
        (id, is_parent): (&'a str, bool),
        writes: &'s BindingList<'a>,
        at: SourcePosition,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> &'s TypeTarget<'a> {
        let (setup_complete, ambiguous) = if is_parent {
            parent_capture(owner, self.scope(id).is_some_and(|s| s.module), writes)
        } else {
            (false, false)
        };
        if ambiguous {
            return &self.base().unknown;
        }
        if let Some(trace) = trace {
            trace.scope(id);
        }
        let position = if is_parent && setup_complete {
            SourcePosition {
                line: usize::MAX,
                column: usize::MAX,
            }
        } else {
            at
        };
        reaching(writes, position).unwrap_or(&self.base().unknown)
    }

    pub(super) fn collection_element(
        &self,
        owner: &Node,
        iterable: &str,
        at: SourcePosition,
    ) -> TypeTarget<'a> {
        let Some(scope) = self.scope(owner.id.as_str()) else {
            return TypeTarget::Unknown;
        };
        for (depth, id) in std::iter::once(&owner.id.as_str())
            .chain(scope.parents.iter())
            .enumerate()
        {
            let Some(candidate_scope) = self.scope(id) else {
                return TypeTarget::Unknown;
            };
            if candidate_scope.invalid {
                return TypeTarget::Unknown;
            }
            let Some(writes) = candidate_scope.bindings.get(iterable) else {
                continue;
            };
            if depth > 0 && writes.len() > 1 {
                return TypeTarget::Unknown;
            }
            let Some(last) = writes.iter().rev().find(|write| write.position < at) else {
                return TypeTarget::Unknown;
            };
            match &last.target {
                TypeTarget::Collection { item, .. }
                | TypeTarget::RustIterator { item }
                | TypeTarget::RustCollection { item }
                | TypeTarget::RustSlice { item }
                | TypeTarget::RustTypedContainer { item, .. } => {
                    return (**item).clone();
                }
                TypeTarget::Builtin(name)
                    if matches!(name.as_str(), "list" | "List" | "Sequence" | "Iterable") => {}
                _ => return TypeTarget::Unknown,
            }
            if let Some(element) = self.collection_element_at(id, iterable, last.position) {
                return element;
            }
        }
        TypeTarget::Unknown
    }

    pub(super) fn type_of_expression_tracked_in(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        let base = self.base();
        let expression = normalize_dotted_expression(expression);
        let expression = expression.as_ref();
        if expression.len() > base.limits.name_bytes
            || expression.matches('.').count() > base.limits.alias_depth
        {
            return Some(&base.unknown);
        }
        let linker = crate::languages::by_id(owner.language.as_str()).map(|p| p.linker());
        if let Some(target) = self.lookup(owner, expression, at, trace) {
            let returned = match target {
                TypeTarget::Callable(callable) => self.return_type(callable, trace),
                TypeTarget::CallableReturn(ret) => Some(ret.as_ref()),
                TypeTarget::ClassType(inner) => Some(inner.as_ref()),
                other => linker.and_then(|l| {
                    l.callable_target_return(self.as_lookup(), other, owner, at, resolver, trace)
                }),
            };
            if let Some(returned) = returned {
                return Some(returned);
            }
        }
        if let Some(constructor) =
            linker.and_then(|l| l.constructor_symbol(owner, expression, at, resolver))
        {
            if let Some(target) = self.borrow_symbol(constructor, trace) {
                return Some(target);
            }
        }
        self.borrow_return_symbol(
            self.resolve_callable_symbol_tracked(owner, expression, at, resolver, trace),
            trace,
        )
    }

    pub(super) fn callable_expression_tracked(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&'a Node> {
        let base = self.base();
        let expression = normalize_dotted_expression(expression);
        let expression = expression.as_ref();
        if expression.len() > base.limits.name_bytes
            || expression.matches('.').count() > base.limits.alias_depth
        {
            return None;
        }
        match self.resolve_callable_symbol_tracked(owner, expression, at, resolver, trace) {
            Symbol::Callable(callable) => Some(callable),
            _ => None,
        }
    }

    fn resolve_callable_symbol_tracked(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Symbol<'a> {
        if let Some(TypeTarget::Callable(callable)) = self.lookup(owner, expression, at, trace) {
            return Symbol::Callable(callable);
        }
        if let Some((receiver, member)) = expression.rsplit_once('.') {
            if self.lookup(owner, receiver, at, trace).is_none()
                && matches!(
                    resolver.resolve_symbol(owner, receiver, at, SymbolRole::Type),
                    Symbol::Type(TypeTarget::Local(node))
                        if matches!(node.kind.as_str(), "class" | "struct" | "interface" | "enum")
                )
            {
                return resolver.resolve_symbol(owner, expression, at, SymbolRole::Callable);
            }
            if let Some(target) = self.value_expression(owner, receiver, at, resolver, trace) {
                if let Some(method) = ValueFlowIndex::object_member(target, member) {
                    return Symbol::Callable(method);
                }
                return resolver.resolve_member(target, member, owner, at);
            }
        }
        resolver.resolve_symbol(owner, expression, at, SymbolRole::Callable)
    }

    pub(super) fn value_expression(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        let base = self.base();
        if expression.len() > base.limits.name_bytes
            || expression.matches('.').count() > base.limits.alias_depth
        {
            return None;
        }
        if let Some(target) = self.lookup(owner, expression, at, trace) {
            if !matches!(target, TypeTarget::Unknown)
                || owner
                    .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
                    .as_str()
                    != Some(expression)
                || owner.rebinding_names().any(|r| r == expression)
            {
                return Some(target);
            }
        }
        if let Some((receiver, member)) = expression.rsplit_once('.') {
            let linker =
                crate::languages::by_id(owner.language.as_str()).map(|profile| profile.linker());
            if let Some(class) = self
                .value_expression(owner, receiver, at, resolver, trace)
                .and_then(|target| linker.and_then(|l| l.local_receiver_class(target)))
            {
                return self.field_type(class, member, trace);
            }
        }
        self.borrow_symbol(
            resolver.resolve_symbol(owner, expression, at, SymbolRole::Type),
            trace,
        )
    }

    fn borrow_symbol(
        &self,
        symbol: Symbol<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        let base = self.base();
        match symbol {
            Symbol::Callable(node) => self.return_type(node, trace),
            Symbol::Type(TypeTarget::Local(node)) => base.local_types.get(node.id.as_str()),
            Symbol::Ambiguous => Some(&base.ambiguous),
            Symbol::Type(TypeTarget::Ambiguous) => Some(&base.ambiguous),
            _ => None,
        }
    }

    fn borrow_return_symbol(
        &self,
        symbol: Symbol<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        match symbol {
            Symbol::Callable(node) => self.return_type(node, trace),
            Symbol::Ambiguous => Some(&self.base().ambiguous),
            _ => None,
        }
    }
}

pub(in crate::linker) fn resolve_type<'a>(
    scope: &'a Node,
    expression: &crate::semantic::types::primitives::TypeExpr,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
    limits: super::types::SemanticLimits,
) -> TypeTarget<'a> {
    use super::types::{node_position, symbol_type};
    use super::validation::valid_type;
    use crate::semantic::types::primitives::TypeExpr;
    use std::borrow::Cow;

    let Some((mut scope, mut expression, mut at)) = guard_proven(scope, expression, at, resolver)
    else {
        return TypeTarget::Unknown;
    };
    let mut visited = Vec::new();
    for _ in 0..limits.alias_depth {
        let linker = crate::languages::by_id(scope.language.as_str()).map(|p| p.linker());
        if let Some(inner) = unqualified_field(scope, &expression, at, resolver) {
            expression = Cow::Owned(inner);
            continue;
        }
        if let Some(resolved) = valid_type(&expression, limits, 0)
            .then(|| {
                linker.and_then(|l| {
                    l.resolve_special_type_expr(scope, &expression, at, resolver, limits)
                })
            })
            .flatten()
        {
            return resolved;
        }
        if let TypeExpr::Applied { base, args } = &*expression {
            return if valid_type(&expression, limits, 0) {
                resolver.resolve_applied(scope, base, args, at)
            } else {
                TypeTarget::Unknown
            };
        }
        let TypeExpr::Named { name } = &*expression else {
            return TypeTarget::Unknown;
        };
        if name.is_empty() || name.len() > limits.name_bytes {
            return TypeTarget::Unknown;
        }
        let target = symbol_type(resolver.resolve_symbol(scope, name, at, SymbolRole::Type));
        let TypeTarget::Local(node) = &target else {
            return target;
        };
        if let Some(special) = crate::languages::by_id(node.language.as_str())
            .and_then(|profile| profile.linker().special_type_alias_target(node, resolver))
        {
            return special;
        }
        let alias = match load_node_type_alias(node, resolver) {
            Ok(Some(alias)) => alias,
            Ok(None) => return target,
            Err(()) => return TypeTarget::Unknown,
        };
        if visited.contains(&node.id.as_str()) {
            return TypeTarget::Unknown;
        }
        visited.push(node.id.as_str());
        expression = alias;
        scope = node;
        at = node_position(node);
    }
    TypeTarget::Unknown
}

type TypeQuery<'a, 'e> = (
    &'a Node,
    std::borrow::Cow<'e, crate::semantic::types::primitives::TypeExpr>,
    SourcePosition,
);

/// The query to resolve: a guard proof asks for the type its guard declares to narrow to,
/// read in the guard's own scope.
fn guard_proven<'a, 'e>(
    scope: &'a Node,
    expression: &'e crate::semantic::types::primitives::TypeExpr,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<TypeQuery<'a, 'e>> {
    use std::borrow::Cow;
    let Some(callee) = expression.marked_name(TypeMarker::GuardProof) else {
        return Some((scope, Cow::Borrowed(expression), at));
    };
    let Symbol::Callable(guard) = resolver.resolve_symbol(scope, callee, at, SymbolRole::Callable)
    else {
        return None;
    };
    let proven = resolver
        .value_flow(guard)?
        .return_type
        .as_ref()?
        .marked(TypeMarker::Narrows)?;
    Some((
        guard,
        Cow::Owned(proven.clone()),
        super::types::node_position(guard),
    ))
}

/// The argument of a field qualifier, unless the workspace declares that name itself.
fn unqualified_field<'a>(
    scope: &'a Node,
    expression: &crate::semantic::types::primitives::TypeExpr,
    at: SourcePosition,
    resolver: &dyn SemanticResolver<'a>,
) -> Option<crate::semantic::types::primitives::TypeExpr> {
    let (qualifier, inner) = crate::languages::types::syntax_for_language(scope.language.as_str())
        .unqualified(expression)?;
    let declared = resolver.resolve_symbol(scope, qualifier, at, SymbolRole::Type);
    (!matches!(declared, Symbol::Type(TypeTarget::Local(_)))).then_some(inner)
}

fn load_node_type_alias<'a, 'r>(
    node: &'a Node,
    resolver: &'r dyn SemanticResolver<'a>,
) -> Result<Option<std::borrow::Cow<'r, crate::semantic::types::primitives::TypeExpr>>, ()> {
    use crate::semantic::types::primitives::TypeExpr;
    use serde::Deserialize;
    use std::borrow::Cow;
    if let Some(alias) = resolver
        .value_flow(node)
        .and_then(|facts| facts.alias_type.as_ref())
    {
        return Ok(Some(Cow::Borrowed(alias)));
    }
    let encoded = match resolver.raw_value_flow(node) {
        Some(raw) => &raw["alias_type"],
        None if resolver.has_typed_flows() => return Ok(None),
        None => &node.detail_entry(crate::models::details::NodeDetailKey::VALUE_FLOW)["alias_type"],
    };
    if encoded.is_null() {
        return Ok(None);
    }
    TypeExpr::deserialize(encoded)
        .map(|alias| Some(Cow::Owned(alias)))
        .map_err(|_| ())
}

pub(crate) fn stored_type_expr(
    annotation: &crate::semantic::types::primitives::TypeAnnotation,
    language: &str,
) -> TypeExpr {
    if let Some(expression) = crate::languages::by_id(language)
        .and_then(|profile| profile.linker().stored_type_expr(annotation))
    {
        return expression;
    }
    let TypeExpr::Path { segments, args, .. } = &annotation.expr else {
        return TypeExpr::Named {
            name: annotation.text.clone(),
        };
    };
    let name = segments.join(".");
    let element = match args.as_slice() {
        [TypeExpr::Path { segments, args, .. }] if args.is_empty() => Some(segments.join(".")),
        _ => None,
    };
    match element {
        Some(element) if matches!(name.as_str(), "list" | "List" | "Sequence" | "Iterable") => {
            TypeExpr::Applied {
                base: name,
                args: vec![TypeExpr::Named { name: element }],
            }
        }
        _ => TypeExpr::Named { name },
    }
}

impl<'a> ValueFlowLookup<'a> for ValueFlowIndex<'a> {
    fn lookup(
        &self,
        owner: &Node,
        name: &str,
        at: SourcePosition,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        ValueFlowIndex::lookup(self, owner, name, at, trace)
    }

    fn return_type(
        &self,
        callable: &Node,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        ValueFlowIndex::return_type(self, callable, trace)
    }

    fn async_return_type(&self, node: &Node) -> Option<&TypeTarget<'a>> {
        ValueFlowIndex::async_return_type(self, node)
    }

    fn field_type(
        &self,
        class: &Node,
        name: &str,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        ValueFlowIndex::field_type(self, class, name, trace)
    }

    fn type_of_expression_tracked(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        ValueFlowIndex::type_of_expression_tracked(self, owner, expression, at, resolver, trace)
    }
}

impl<'a> ValueFlowLookup<'a> for WaveOverlay<'a> {
    fn lookup(
        &self,
        owner: &Node,
        name: &str,
        at: SourcePosition,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        (self as &dyn IndexAccess<'a>).lookup_in(owner, name, at, trace, true)
    }

    fn return_type(
        &self,
        callable: &Node,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        self.base.return_type(callable, trace)
    }

    fn async_return_type(&self, node: &Node) -> Option<&TypeTarget<'a>> {
        self.base.async_return_type(node)
    }

    fn field_type(
        &self,
        class: &Node,
        name: &str,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        self.base.field_type(class, name, trace)
    }

    fn type_of_expression_tracked(
        &self,
        owner: &'a Node,
        expression: &str,
        at: SourcePosition,
        resolver: &dyn SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<&TypeTarget<'a>> {
        (self as &dyn IndexAccess<'a>)
            .type_of_expression_tracked_in(owner, expression, at, resolver, trace)
    }
}

/// What reading a multi-write binding from a parent scope means for `owner`: whether the parent's
/// setup finished (reads see the final write) and whether the writes disagree (the read is ambiguous).
fn parent_capture(owner: &Node, module: bool, writes: &BindingList<'_>) -> (bool, bool) {
    let linker = crate::languages::by_id(owner.language.as_str()).map(|p| p.linker());
    let setup_complete = linker.is_some_and(|l| l.setup_scope_complete(owner, module));
    let immutable_capture = linker.is_some_and(|l| l.stable_immutable_capture(writes));
    let uniform_capture = writes.first().is_some_and(|first| {
        !matches!(first.target, TypeTarget::Unknown | TypeTarget::Ambiguous)
            && writes
                .iter()
                .all(|write| super::types::same_target(&first.target, &write.target))
    });
    let ambiguous = writes.len() > 1 && !setup_complete && !immutable_capture && !uniform_capture;
    (setup_complete, ambiguous)
}

fn normalize_binding_target<'t, 'a>(
    mut target: &'t TypeTarget<'a>,
    linker: Option<&dyn crate::linker::profile::LanguageLinker>,
) -> &'t TypeTarget<'a> {
    if let Some(linker) = linker {
        loop {
            let next = linker.unwrap_reference(target);
            if std::ptr::eq(target, next) {
                break;
            }
            target = next;
        }
    }
    target
}

/// Keeps the prior target of a rebinding when the new one is unknown or the same after unwrapping
/// references; conflicting targets become unknown.
pub(super) fn finalize_binding_target<'a>(
    owner: &Node,
    prev_target: Option<TypeTarget<'a>>,
    evaluated: TypeTarget<'a>,
) -> TypeTarget<'a> {
    let linker = crate::languages::by_id(owner.language.as_str()).map(|profile| profile.linker());
    match prev_target {
        Some(prev)
            if matches!(evaluated, TypeTarget::Unknown)
                || same_target(
                    normalize_binding_target(&prev, linker),
                    normalize_binding_target(&evaluated, linker),
                ) =>
        {
            prev
        }
        Some(_) => TypeTarget::Unknown,
        None => evaluated,
    }
}

fn normalize_dotted_expression(expression: &str) -> Cow<'_, str> {
    let expression = expression.trim();
    if !expression.contains('.') {
        return Cow::Borrowed(expression);
    }
    if expression.split('.').all(|part| part.trim() == part) {
        return Cow::Borrowed(expression);
    }
    let mut normalized = String::with_capacity(expression.len());
    for (index, part) in expression.split('.').enumerate() {
        if index > 0 {
            normalized.push('.');
        }
        normalized.push_str(part.trim());
    }
    Cow::Owned(normalized)
}

fn reaching<'a, 'b>(writes: &'b [Binding<'a>], at: SourcePosition) -> Option<&'b TypeTarget<'a>> {
    if let [binding] = writes {
        return (binding.position < at && binding.valid_until.is_none_or(|until| at < until))
            .then_some(&binding.target);
    }
    let end = writes.partition_point(|binding| binding.position < at);
    for binding in writes[..end].iter().rev().take(32) {
        if binding.valid_until.is_none_or(|until| at < until) {
            return Some(&binding.target);
        }
        if !binding.restores_previous {
            return None;
        }
    }
    None
}
