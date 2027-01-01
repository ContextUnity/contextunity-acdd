mod events;
use events::{
    build_definitions, collect_binding_events, collect_inferred_returns, collect_replay_events,
    converged, guard_range_end, index_nodes_by_name, initializer_arms, sort_owners,
};

use super::lookup::{finalize_binding_target, resolve_type, GuardProof, ValueFlowIndex};
use super::scope_init::{field_owner, initialize_scope};
use super::types::{
    duplicate_position, flow_dependent, node_position, same_fields, same_target, Binding,
    BindingEvent, Definitions, Epochs, NamedNodes, ReadEpochs, ReadTrace, Scope, ScopeFacts,
    SemanticLimits, SemanticResolver, TypeTarget,
};

const PARALLEL_VALUE_FLOW_MIN_OWNERS: usize = 1024;

fn map_wave<'b, T: Sync, R: Send>(
    items: &'b [T],
    parallel: bool,
    eval: impl Fn(&'b T) -> R + Sync,
) -> Vec<R> {
    if parallel {
        items.par_iter().map(&eval).collect()
    } else {
        items.iter().map(eval).collect()
    }
}

fn map_tracked_wave<'b, T: Sync, S: Send, R: Send>(
    items: &'b [T],
    slots: &mut [S],
    parallel: bool,
    eval: impl Fn(&'b T, &mut S) -> R + Sync,
) -> Vec<R> {
    if parallel {
        items
            .par_iter()
            .zip(slots.par_iter_mut())
            .map(|(item, slot)| eval(item, slot))
            .collect()
    } else {
        items
            .iter()
            .zip(slots.iter_mut())
            .map(|(item, slot)| eval(item, slot))
            .collect()
    }
}

struct EvaluatedBinding<'raw, 'a> {
    binding: BindingEvent<'raw, 'a>,
    target: TypeTarget<'a>,
    guard_until: Option<SourcePosition>,
    collection_element: Option<TypeTarget<'a>>,
}

struct WaveCtx<'a, 'd, R> {
    resolver: &'d R,
    definitions: &'d Definitions<'a>,
    parallel: bool,
}

impl<R> Copy for WaveCtx<'_, '_, R> {}

impl<R> Clone for WaveCtx<'_, '_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

use crate::linker::profile::ProfileLinker;
use crate::models::interner::{LinkerInterner, SymbolId};
use crate::models::{Facts, Node};
use crate::semantic::types::{
    model::{ValueExpr, ValueFlowFacts},
    primitives::SourcePosition,
};
use hashbrown::HashMap;
use rayon::prelude::*;
use std::collections::BTreeMap;

fn project_fields<'a>(
    fields: &mut HashMap<&'a str, HashMap<String, TypeTarget<'a>>>,
    owners: &[&'a Node],
    resolver: &impl SemanticResolver<'a>,
) {
    let mut seen = hashbrown::HashSet::new();
    for owner in owners {
        if seen.insert(owner.language) {
            if let Some(profile) = crate::languages::by_id(owner.language.as_str()) {
                profile.linker().project_fields(fields, owners, resolver);
            }
        }
    }
}

/// One scope's declared async and collection result types. Depends only on the resolver, never
/// on index state, so scopes are computed in any order and recorded in owner order.
#[derive(Default)]
struct ScopeMetadata<'a, 'f> {
    async_return: Option<TypeTarget<'a>>,
    async_element: Option<TypeTarget<'a>>,
    elements: Vec<(&'f str, SourcePosition, TypeTarget<'a>)>,
    return_element: Option<TypeTarget<'a>>,
}

fn scope_metadata<'a, 'f>(
    node: &'a Node,
    facts: &'f ValueFlowFacts,
    scope: &Scope<'a>,
    resolver: &impl SemanticResolver<'a>,
    limits: SemanticLimits,
) -> ScopeMetadata<'a, 'f> {
    let mut metadata = ScopeMetadata::default();
    let Some(linker) = crate::languages::by_id(node.language.as_str())
        .filter(|_| !scope.invalid)
        .map(|profile| profile.linker())
    else {
        return metadata;
    };
    if let Some(async_type) = facts
        .async_return_type
        .as_ref()
        .filter(|_| linker.supports_async_return(node))
    {
        let returned = resolve_type(node, async_type, node_position(node), resolver, limits);
        if !matches!(returned, TypeTarget::Unknown | TypeTarget::Ambiguous) {
            metadata.async_return = Some(returned);
        }
        metadata.async_element =
            linker.collection_return_element(node, async_type, resolver, limits);
    }
    if !linker.supports_collection_facts() {
        return metadata;
    }
    for fact in facts.collection_elements() {
        let element = resolve_type(node, &fact.element_type, fact.position, resolver, limits);
        if !matches!(element, TypeTarget::Unknown | TypeTarget::Ambiguous) {
            metadata
                .elements
                .push((fact.name.as_str(), fact.position, element));
        }
    }
    if matches!(node.kind.as_str(), "function" | "method") {
        metadata.return_element = facts.return_type.as_ref().and_then(|return_type| {
            linker.collection_return_element(node, return_type, resolver, limits)
        });
    }
    metadata
}

impl<'a> ValueFlowIndex<'a> {
    /// Builds value-flow summaries across `all` using default semantic limits.
    pub fn build(all: &'a BTreeMap<String, Facts>, resolver: &impl SemanticResolver<'a>) -> Self {
        Self::build_with_limits(all, resolver, SemanticLimits::default())
    }

    /// Builds value-flow summaries across `all` with caller-specified `limits`.
    pub fn build_with_limits(
        all: &'a BTreeMap<String, Facts>,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
    ) -> Self {
        Self::build_from_map(all, resolver, limits, false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn build_parallel_from_map(
        all: &'a BTreeMap<String, Facts>,
        resolver: &impl SemanticResolver<'a>,
    ) -> Self {
        Self::build_from_map(all, resolver, SemanticLimits::default(), true)
    }

    fn build_from_map(
        all: &'a BTreeMap<String, Facts>,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
        allow_parallel: bool,
    ) -> Self {
        let nodes: Vec<&Node> = all.values().flat_map(|facts| &facts.nodes).collect();
        let interner = LinkerInterner::from_catalog(all);
        let by_id: HashMap<SymbolId, &Node> = nodes
            .iter()
            .map(|node| {
                (
                    interner
                        .lookup_symbol(&node.id)
                        .expect("catalog node id is interned"),
                    *node,
                )
            })
            .collect();
        Self::build_initialized(
            all,
            nodes,
            &interner,
            &by_id,
            resolver,
            limits,
            allow_parallel,
        )
    }

    pub(crate) fn build_parallel(
        all: &'a dyn crate::FactsLookup,
        nodes: Vec<&'a Node>,
        interner: &LinkerInterner<'a>,
        by_id: &HashMap<SymbolId, &'a Node>,
        resolver: &impl SemanticResolver<'a>,
    ) -> Self {
        Self::build_initialized(
            all,
            nodes,
            interner,
            by_id,
            resolver,
            SemanticLimits::default(),
            true,
        )
    }

    pub(super) fn build_initialized(
        all: &'a dyn crate::FactsLookup,
        nodes: Vec<&'a Node>,
        interner: &crate::models::interner::LinkerInterner<'a>,
        by_id: &HashMap<crate::models::interner::SymbolId, &'a Node>,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
        allow_parallel: bool,
    ) -> Self {
        let owners = sort_owners(nodes);
        let parallel = allow_parallel && owners.len() >= PARALLEL_VALUE_FLOW_MIN_OWNERS;
        let by_name = index_nodes_by_name(&owners);
        let mut index = Self::new_empty(owners.len(), limits);
        let mut raw = HashMap::with_capacity(owners.len());
        let initialized = map_wave(&owners, parallel, |&node| {
            initialize_scope(node, &by_name, resolver, limits)
        });
        // Every wave reads a frozen `&ValueFlowIndex` snapshot (with per-item thread-local
        // `ReadTrace` in fixed-point rounds) and commits mutations in deterministic sorted-owner
        // order so 1-thread, N-thread, and file-order permutations are bit-identical.
        let metadata = map_wave(&initialized, parallel, |(node, facts, scope, _)| {
            scope_metadata(node, facts, scope, resolver, limits)
        });
        for ((node, _, _, _), metadata) in initialized.iter().zip(metadata) {
            index.record_scope_metadata(node, metadata);
        }
        for (node, facts, scope, returned) in initialized {
            index.returns.insert(node.id.as_str(), returned);
            index
                .local_types
                .insert(node.id.as_str(), TypeTarget::Local(node));
            index.scopes.insert(node.id.as_str(), scope);
            raw.insert(node.id.as_str(), facts);
        }
        let definitions = build_definitions(&owners);
        let ctx = WaveCtx {
            resolver,
            definitions: &definitions,
            parallel,
        };
        let file_groups: Vec<&[&Node]> = owners
            .chunk_by(|left, right| left.path == right.path)
            .collect();
        index.evaluate_slot_macros(&owners, &raw, resolver, &definitions);
        let ordered = index.evaluate_scope_bindings(&file_groups, &raw, ctx);
        let mut field_events = index.evaluate_field_facts(&file_groups, &raw, &by_name, ctx);
        project_fields(&mut index.fields, &owners, resolver);
        let replay_changed = index.replay_initial_bindings(&file_groups, &ordered, ctx);
        index.run_fixed_point_iteration(
            &owners,
            &raw,
            &ordered,
            &mut field_events,
            replay_changed,
            ctx,
        );
        index.compute_call_result_hints(all, interner, by_id, resolver, limits);
        index
    }

    fn record_scope_metadata(&mut self, node: &'a Node, metadata: ScopeMetadata<'a, '_>) {
        let id = node.id.as_str();
        if let Some(returned) = metadata.async_return {
            self.async_returns.insert(id, returned);
        }
        if let Some(element) = metadata.async_element {
            self.async_return_collection_elements.insert(id, element);
        }
        for (name, position, element) in metadata.elements {
            self.collection_elements
                .entry(id)
                .or_default()
                .entry(name.to_owned())
                .or_default()
                .push((position, element));
        }
        if let Some(element) = metadata.return_element {
            self.return_collection_elements.insert(id, element);
        }
    }

    fn evaluate_slot_macros(
        &mut self,
        owners: &[&'a Node],
        raw: &HashMap<&'a str, ScopeFacts<'a>>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) {
        use hashbrown::hash_map::Entry;
        for owner in owners {
            let facts = &raw[owner.id.as_str()];
            if owner.kind != crate::models::tags::NodeKind::Module
                || !facts.component_macros().any(|fact| {
                    fact.role == crate::semantic::types::framework_facts::ComponentMacroRole::Slots
                })
            {
                continue;
            }
            for slot in facts.vue_slots() {
                let target = if self.scopes[owner.id.as_str()].invalid {
                    TypeTarget::Unknown
                } else {
                    self.evaluate(
                        owner,
                        &ValueExpr::Annotated {
                            type_expr: slot.type_expr.clone(),
                        },
                        slot.position,
                        resolver,
                        Some(definitions),
                    )
                };
                match self
                    .component_slots
                    .entry(owner.id.as_str())
                    .or_default()
                    .entry((slot.slot.clone(), slot.binding.clone()))
                {
                    Entry::Vacant(entry) => {
                        entry.insert(target);
                    }
                    Entry::Occupied(mut entry) => {
                        entry.insert(TypeTarget::Ambiguous);
                    }
                }
            }
        }
    }

    fn evaluate_scope_bindings<'raw, R: SemanticResolver<'a>>(
        &mut self,
        file_groups: &[&[&'a Node]],
        raw: &'raw HashMap<&'a str, ScopeFacts<'a>>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> HashMap<&'a str, Vec<(BindingEvent<'raw, 'a>, usize)>> {
        let index = &*self;
        let evaluated_groups = map_wave(file_groups, ctx.parallel, |group| {
            group
                .iter()
                .map(|&owner| {
                    let facts = &raw[owner.id.as_str()];
                    let mut bindings =
                        collect_binding_events(owner, facts, ctx.resolver.value_flow(owner));
                    bindings.sort_by_key(|binding| binding.position);
                    let evaluated = bindings
                        .into_iter()
                        .filter(|binding| !index.has_known_callback_param(owner, *binding))
                        .map(|binding| {
                            let target = index.evaluate_single_binding(
                                owner,
                                binding,
                                ctx.resolver,
                                ctx.definitions,
                            );
                            let guard_until = guard_range_end(binding.value);
                            let collection_element = guard_until
                                .is_none()
                                .then(|| {
                                    index.resolve_collection_return_element(
                                        owner,
                                        binding,
                                        &target,
                                        ctx.resolver,
                                    )
                                })
                                .flatten();
                            EvaluatedBinding {
                                binding,
                                target,
                                guard_until,
                                collection_element,
                            }
                        })
                        .collect::<Vec<_>>();
                    (owner, evaluated)
                })
                .collect::<Vec<_>>()
        });
        let total_owners = file_groups.iter().map(|group| group.len()).sum();
        let mut ordered = HashMap::with_capacity(total_owners);
        for (owner, evaluated) in evaluated_groups.into_iter().flatten() {
            let mut events = Vec::with_capacity(evaluated.len());
            for item in evaluated {
                if self.has_known_callback_param(owner, item.binding) {
                    continue;
                }
                if let Some(until) = item.guard_until {
                    // A call that proves no type leaves the argument's reaching type in force.
                    if !matches!(item.target, TypeTarget::Unknown) {
                        let proofs = self.proofs.entry(owner.id.as_str()).or_default();
                        proofs
                            .entry(item.binding.name)
                            .or_default()
                            .push(GuardProof {
                                position: item.binding.position,
                                until,
                                target: item.target,
                            });
                    }
                    continue;
                }
                if let Some(element) = item.collection_element {
                    self.record_collection_element(owner, item.binding, element);
                }
                let write = Binding {
                    position: item.binding.position,
                    target: item.target,
                    valid_until: match item.binding.value {
                        ValueExpr::LoopElement { body_end, .. }
                        | ValueExpr::Scoped { body_end, .. } => Some(*body_end),
                        _ => None,
                    },
                    restores_previous: crate::languages::by_id(owner.language.as_str())
                        .is_none_or(|profile| profile.linker().scoped_binding_restores())
                        && matches!(item.binding.value, ValueExpr::Scoped { .. }),
                    immutable_initializer: item.binding.immutable_initializer,
                };
                let event_index = self
                    .scopes
                    .get_mut(owner.id.as_str())
                    .expect("scope indexed")
                    .record_write(
                        item.binding.name,
                        write,
                        matches!(item.binding.value, ValueExpr::CallbackParam { .. }),
                    );
                events.push((item.binding, event_index));
            }
            ordered.insert(owner.id.as_str(), events);
        }
        ordered
    }

    fn has_known_callback_param(&self, owner: &'a Node, binding: BindingEvent<'_, 'a>) -> bool {
        matches!(binding.value, ValueExpr::CallbackParam { .. })
            && self
                .scopes
                .get(owner.id.as_str())
                .and_then(|scope| scope.bindings.get(binding.name))
                .is_some_and(|list| {
                    list.iter()
                        .any(|existing| !matches!(existing.target, TypeTarget::Unknown))
                })
    }

    fn prior_binding_target(
        &self,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> (bool, Option<TypeTarget<'a>>) {
        let loop_element = matches!(binding.value, ValueExpr::LoopElement { .. });
        let lexical_scoped = matches!(binding.value, ValueExpr::Scoped { .. });
        let conditional_rebind = binding.conditional && !loop_element && !lexical_scoped;
        let prev_target = conditional_rebind
            .then(|| {
                self.lookup_declared(owner, binding.name, binding.position, trace)
                    .cloned()
            })
            .flatten()
            .filter(|prev| !matches!(prev, TypeTarget::Unknown));
        (conditional_rebind && prev_target.is_none(), prev_target)
    }

    fn evaluate_single_binding(
        &self,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) -> TypeTarget<'a> {
        let (missing_prior, prev_target) = self.prior_binding_target(owner, binding, None);
        if self.scopes[owner.id.as_str()].invalid || missing_prior {
            return TypeTarget::Unknown;
        }
        let evaluated = self.evaluate_binding(owner, binding, resolver, definitions, None);
        finalize_binding_target(owner, prev_target, evaluated)
    }

    /// Evaluates a bound value; a conditional initializer takes the type all its arms share.
    fn evaluate_binding(
        &self,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> TypeTarget<'a> {
        self.trace_loop_element_scopes(owner, binding.value, trace);
        let evaluate = |value: &ValueExpr| {
            let definitions = Some(definitions);
            self.evaluate_tracked(owner, value, binding.position, resolver, definitions, trace)
        };
        initializer_arms(owner, binding, resolver)
            .and_then(|arms| converged(arms, evaluate))
            .unwrap_or_else(|| evaluate(binding.value))
    }

    fn trace_loop_element_scopes(
        &self,
        owner: &'a Node,
        mut value: &ValueExpr,
        trace: Option<&ReadTrace<'a, '_>>,
    ) {
        let Some(trace) = trace else {
            return;
        };
        while let ValueExpr::Scoped { value: inner, .. } = value {
            value = inner;
        }
        if matches!(value, ValueExpr::LoopElement { .. }) {
            if let Some((id, scope)) = self.scopes.get_key_value(owner.id.as_str()) {
                trace.scope(id);
                for parent in &scope.parents {
                    trace.scope(parent);
                }
            }
        }
    }

    fn resolve_collection_return_element(
        &self,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        target: &TypeTarget<'a>,
        resolver: &impl SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        if !crate::languages::by_id(owner.language.as_str())
            .is_some_and(|profile| profile.linker().collection_return(target))
        {
            return None;
        }
        let call = match binding.value {
            ValueExpr::Call { callee, .. } => Some((callee.as_str(), false)),
            ValueExpr::Await { value } => match value.as_ref() {
                ValueExpr::Call { callee, .. } => Some((callee.as_str(), true)),
                _ => None,
            },
            _ => None,
        };
        let (callee, awaited) = call?;
        let callable =
            self.callable_expression_tracked(owner, callee, binding.position, resolver, None)?;
        let return_elements = if awaited {
            &self.async_return_collection_elements
        } else {
            &self.return_collection_elements
        };
        return_elements.get(callable.id.as_str()).cloned()
    }

    fn record_collection_element(
        &mut self,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        element: TypeTarget<'a>,
    ) {
        let already_recorded = self
            .collection_elements
            .get(owner.id.as_str())
            .and_then(|names| names.get(binding.name))
            .is_some_and(|elements| {
                elements
                    .iter()
                    .any(|(position, _)| *position == binding.position)
            });
        if already_recorded {
            return;
        }
        let names = self
            .collection_elements
            .entry(owner.id.as_str())
            .or_default();
        if let Some(elements) = names.get_mut(binding.name) {
            elements.push((binding.position, element));
        } else {
            names.insert(binding.name.to_owned(), vec![(binding.position, element)]);
        }
    }

    fn evaluate_field_facts<'raw, R: SemanticResolver<'a>>(
        &mut self,
        file_groups: &[&[&'a Node]],
        raw: &'raw HashMap<&'a str, ScopeFacts<'a>>,
        by_name: &NamedNodes<'a>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> Vec<(
        &'a Node,
        &'a Node,
        &'raw crate::semantic::types::model::FieldFact,
        TypeTarget<'a>,
    )> {
        let index = &*self;
        let evaluated_groups = map_wave(file_groups, ctx.parallel, |group| {
            let mut group_events = Vec::new();
            for &owner in *group {
                let fields = &raw[owner.id.as_str()].fields;
                if fields.is_empty() {
                    continue;
                }
                let Some(class) = field_owner(owner, by_name, ctx.resolver) else {
                    continue;
                };
                for field in fields {
                    let target = if field.conditional || index.scopes[owner.id.as_str()].invalid {
                        TypeTarget::Unknown
                    } else {
                        index.evaluate(
                            owner,
                            &field.value,
                            field.position,
                            ctx.resolver,
                            Some(ctx.definitions),
                        )
                    };
                    group_events.push((owner, class, field, target));
                }
            }
            group_events
        });
        let mut field_events = Vec::new();
        for (owner, class, field, target) in evaluated_groups.into_iter().flatten() {
            let entry = self
                .fields
                .entry(class.id.as_str())
                .or_default()
                .entry(field.name.clone())
                .or_insert_with(|| target.clone());
            *entry = entry.merge(&target);
            field_events.push((owner, class, field, target));
        }
        field_events
    }

    fn replay_owner_bindings<'raw, R: SemanticResolver<'a>>(
        &self,
        owner: &'a Node,
        events: &[(BindingEvent<'raw, 'a>, usize)],
        ctx: WaveCtx<'a, '_, R>,
    ) -> Vec<(
        &'a Node,
        BindingEvent<'raw, 'a>,
        usize,
        TypeTarget<'a>,
        Option<TypeTarget<'a>>,
    )> {
        let mut updates = Vec::new();
        if self.scopes[owner.id.as_str()].invalid {
            return updates;
        }
        for &(binding, event_index) in events {
            let writes = &self.scopes[owner.id.as_str()].bindings[binding.name];
            let (missing_prior, prev_target) = self.prior_binding_target(owner, binding, None);
            let updated = if duplicate_position(writes, event_index) || missing_prior {
                TypeTarget::Unknown
            } else if flow_dependent(binding.value) || prev_target.is_some() {
                let evaluated =
                    self.evaluate_binding(owner, binding, ctx.resolver, ctx.definitions, None);
                finalize_binding_target(owner, prev_target, evaluated)
            } else {
                continue;
            };
            let collection_element =
                self.resolve_collection_return_element(owner, binding, &updated, ctx.resolver);
            updates.push((owner, binding, event_index, updated, collection_element));
        }
        updates
    }

    fn replay_initial_bindings<R: SemanticResolver<'a>>(
        &mut self,
        file_groups: &[&[&'a Node]],
        ordered: &HashMap<&'a str, Vec<(BindingEvent<'_, 'a>, usize)>>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        let index = &*self;
        let evaluated_groups = map_wave(file_groups, ctx.parallel, |group| {
            group
                .iter()
                .flat_map(|&owner| {
                    index.replay_owner_bindings(owner, &ordered[owner.id.as_str()], ctx)
                })
                .collect::<Vec<_>>()
        });
        let mut changed = false;
        for (owner, binding, event_index, updated, collection_element) in
            evaluated_groups.into_iter().flatten()
        {
            if let Some(element) = collection_element {
                self.record_collection_element(owner, binding, element);
            }
            let slot = &mut self
                .scopes
                .get_mut(owner.id.as_str())
                .expect("scope indexed")
                .bindings
                .get_mut(binding.name)
                .expect("binding indexed")[event_index]
                .target;
            if !same_target(slot, &updated) {
                *slot = updated;
                changed = true;
            }
        }
        changed
    }

    fn run_fixed_point_iteration<R: SemanticResolver<'a>>(
        &mut self,
        owners: &[&'a Node],
        raw: &HashMap<&'a str, ScopeFacts<'a>>,
        ordered: &HashMap<&'a str, Vec<(BindingEvent<'_, 'a>, usize)>>,
        field_events: &mut [(
            &'a Node,
            &'a Node,
            &crate::semantic::types::model::FieldFact,
            TypeTarget<'a>,
        )],
        replay_changed: bool,
        ctx: WaveCtx<'a, '_, R>,
    ) {
        let alias_depth = self.limits.alias_depth;
        let inferred = collect_inferred_returns(owners, raw, &self.scopes);
        let replay_events = collect_replay_events(owners, ordered, &self.scopes);
        let mut epochs = Epochs::default();
        let mut inferred_reads: Vec<Option<ReadEpochs<'a>>> =
            (0..inferred.len()).map(|_| None).collect();
        let mut replay_reads: Vec<Option<ReadEpochs<'a>>> =
            (0..replay_events.len()).map(|_| None).collect();
        let mut field_reads: Vec<Option<ReadEpochs<'a>>> =
            (0..field_events.len()).map(|_| None).collect();
        let mut bindings_pending = replay_changed;
        let mut fields_pending = false;
        for iteration in 0..alias_depth.min(8) {
            let returns_changed = self.step_inferred_returns(
                &inferred,
                &mut inferred_reads,
                &mut epochs,
                iteration,
                ctx,
            );
            let bindings_changed = if returns_changed || bindings_pending || iteration > 0 {
                self.step_replay_bindings(&replay_events, &mut replay_reads, &mut epochs, ctx)
            } else {
                false
            };
            bindings_pending = false;
            let fields_changed =
                if returns_changed || bindings_changed || fields_pending || iteration == 0 {
                    self.step_field_events(owners, field_events, &mut field_reads, &mut epochs, ctx)
                } else {
                    false
                };
            fields_pending = fields_changed;
            if !returns_changed && !bindings_changed && !fields_changed {
                break;
            }
        }
    }

    fn step_inferred_returns<R: SemanticResolver<'a>>(
        &mut self,
        inferred: &[(&'a Node, &ValueExpr, SourcePosition)],
        inferred_reads: &mut [Option<ReadEpochs<'a>>],
        epochs: &mut Epochs<'a>,
        iteration: usize,
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        let index = &*self;
        let epoch_snapshot = &*epochs;
        let updates = map_tracked_wave(
            inferred,
            inferred_reads,
            ctx.parallel,
            |&(owner, value, position), reads| {
                if (iteration > 0 && !flow_dependent(value))
                    || reads
                        .as_ref()
                        .is_some_and(|reads| !reads.dirty(epoch_snapshot))
                {
                    return None;
                }
                let target = if flow_dependent(value) {
                    ReadTrace::trace_item(epoch_snapshot, reads, |trace| {
                        index.evaluate_tracked(
                            owner,
                            value,
                            position,
                            ctx.resolver,
                            Some(ctx.definitions),
                            Some(trace),
                        )
                    })
                } else {
                    index.evaluate(owner, value, position, ctx.resolver, Some(ctx.definitions))
                };
                Some(target)
            },
        );
        let mut changed = false;
        for ((owner, _, _), target) in inferred.iter().zip(updates) {
            let Some(target) = target else {
                continue;
            };
            let previous = self
                .returns
                .get_mut(owner.id.as_str())
                .expect("return indexed");
            if !same_target(previous, &target) {
                *previous = target;
                epochs.bump_return(owner.id.as_str());
                changed = true;
            }
        }
        changed
    }

    fn step_replay_bindings<R: SemanticResolver<'a>>(
        &mut self,
        replay_events: &[(&'a Node, BindingEvent<'_, 'a>, usize)],
        replay_reads: &mut [Option<ReadEpochs<'a>>],
        epochs: &mut Epochs<'a>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        let index = &*self;
        let epoch_snapshot = &*epochs;
        let updates = map_tracked_wave(
            replay_events,
            replay_reads,
            ctx.parallel,
            |&(owner, binding, event_index), reads| {
                if reads
                    .as_ref()
                    .is_some_and(|reads| !reads.dirty(epoch_snapshot))
                {
                    return None;
                }
                let writes = &index.scopes[owner.id.as_str()].bindings[binding.name];
                let target = ReadTrace::trace_item(epoch_snapshot, reads, |trace| {
                    if duplicate_position(writes, event_index) {
                        TypeTarget::Unknown
                    } else {
                        let (missing_prior, prev_target) =
                            index.prior_binding_target(owner, binding, Some(trace));
                        if missing_prior {
                            TypeTarget::Unknown
                        } else {
                            let evaluated = index.evaluate_binding(
                                owner,
                                binding,
                                ctx.resolver,
                                ctx.definitions,
                                Some(trace),
                            );
                            finalize_binding_target(owner, prev_target, evaluated)
                        }
                    }
                });
                let collection_element =
                    index.resolve_collection_return_element(owner, binding, &target, ctx.resolver);
                Some((target, collection_element))
            },
        );
        let mut changed = false;
        for ((owner, binding, event_index), update) in replay_events.iter().zip(updates) {
            let Some((target, collection_element)) = update else {
                continue;
            };
            if let Some(element) = collection_element {
                self.record_collection_element(owner, *binding, element);
            }
            let previous = &mut self
                .scopes
                .get_mut(owner.id.as_str())
                .expect("scope indexed")
                .bindings
                .get_mut(binding.name)
                .expect("binding indexed")[*event_index]
                .target;
            if !same_target(previous, &target) {
                *previous = target;
                epochs.bump_scope(owner.id.as_str());
                changed = true;
            }
        }
        changed
    }

    fn step_field_events<R: SemanticResolver<'a>>(
        &mut self,
        owners: &[&'a Node],
        field_events: &mut [(
            &'a Node,
            &'a Node,
            &crate::semantic::types::model::FieldFact,
            TypeTarget<'a>,
        )],
        field_reads: &mut [Option<ReadEpochs<'a>>],
        epochs: &mut Epochs<'a>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        let index = &*self;
        let epoch_snapshot = &*epochs;
        let updates = map_tracked_wave(
            field_events,
            field_reads,
            ctx.parallel,
            |(owner, _, field, target), reads| {
                if field.conditional
                    || index.scopes[owner.id.as_str()].invalid
                    || !flow_dependent(&field.value)
                    || reads
                        .as_ref()
                        .is_some_and(|reads| !reads.dirty(epoch_snapshot))
                {
                    return None;
                }
                let updated = ReadTrace::trace_item(epoch_snapshot, reads, |trace| {
                    index.evaluate_tracked(
                        owner,
                        &field.value,
                        field.position,
                        ctx.resolver,
                        Some(ctx.definitions),
                        Some(trace),
                    )
                });
                (!same_target(target, &updated)).then_some(updated)
            },
        );
        let mut field_targets_changed = false;
        for ((_, _, _, target), updated) in field_events.iter_mut().zip(updates) {
            if let Some(updated) = updated {
                *target = updated;
                field_targets_changed = true;
            }
        }
        if !field_targets_changed {
            return false;
        }
        let mut fields: HashMap<&str, HashMap<String, TypeTarget<'a>>> = HashMap::new();
        for (_, class, field, target) in field_events.iter() {
            let entry = fields
                .entry(class.id.as_str())
                .or_default()
                .entry(field.name.clone())
                .or_insert_with(|| target.clone());
            *entry = entry.merge(target);
        }
        project_fields(&mut fields, owners, ctx.resolver);
        let changed = !same_fields(&self.fields, &fields);
        if changed {
            epochs.bump_fields();
        }
        self.fields = fields;
        changed
    }
}
