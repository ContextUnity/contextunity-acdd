mod events;
use events::{
    build_definitions, collect_binding_events, collect_inferred_returns, collect_replay_events,
    converged, guard_range_end, index_nodes_by_name, initializer_arms, sort_owners,
};

use super::lookup::{finalize_binding_target, resolve_type, GuardProof, ValueFlowIndex};
use super::scope_init::{field_owner, initialize_scope};
use super::types::{
    duplicate_position, flow_dependent, node_position, same_fields, same_target, Binding,
    BindingEvent, Definitions, Epochs, InitializedScope, NamedNodes, ReadEpochs, ReadTrace, Scope,
    ScopeFacts, SemanticLimits, SemanticResolver, TypeTarget,
};

use crate::languages::profile::ProfileLinker;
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
            |nodes, names| {
                nodes
                    .iter()
                    .map(|&node| initialize_scope(node, names, resolver, limits))
                    .collect()
            },
        )
    }

    pub(crate) fn build_parallel(
        all: &'a dyn crate::FactsLookup,
        nodes: Vec<&'a Node>,
        interner: &LinkerInterner<'a>,
        by_id: &HashMap<SymbolId, &'a Node>,
        resolver: &impl SemanticResolver<'a>,
    ) -> Self {
        let limits = SemanticLimits::default();
        Self::build_initialized(
            all,
            nodes,
            interner,
            by_id,
            resolver,
            limits,
            |nodes, names| {
                if nodes.len() >= 8192 {
                    nodes
                        .par_iter()
                        .map(|&node| initialize_scope(node, names, resolver, limits))
                        .collect()
                } else {
                    nodes
                        .iter()
                        .map(|&node| initialize_scope(node, names, resolver, limits))
                        .collect()
                }
            },
        )
    }
    pub(super) fn build_initialized(
        all: &'a dyn crate::FactsLookup,
        nodes: Vec<&'a Node>,
        interner: &crate::models::interner::LinkerInterner<'a>,
        by_id: &HashMap<crate::models::interner::SymbolId, &'a Node>,
        resolver: &impl SemanticResolver<'a>,
        limits: SemanticLimits,
        initialize: impl FnOnce(&[&'a Node], &NamedNodes<'a>) -> Vec<InitializedScope<'a>>,
    ) -> Self {
        let by_name = index_nodes_by_name(&nodes);
        let mut index = Self::new_empty(nodes.len(), limits);
        let mut raw = HashMap::with_capacity(nodes.len());
        let initialized = initialize(&nodes, &by_name);
        // Purity audit: `initialize`, scope metadata and call-result hints read only nodes, facts
        // and the `Sync` resolver, so they shard per scope. Binding, field, replay and fixed-point
        // passes read what earlier owners wrote (Gauss-Seidel) and must stay in owner order.
        let metadata: Vec<_> = initialized
            .par_iter()
            .map(|(node, facts, scope, _)| scope_metadata(node, facts, scope, resolver, limits))
            .collect();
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
        let owners = sort_owners(nodes);
        let definitions = build_definitions(&owners);
        index.evaluate_slot_macros(&owners, &raw, resolver, &definitions);
        let ordered = index.evaluate_scope_bindings(&owners, &raw, resolver, &definitions);
        let mut field_events =
            index.evaluate_field_facts(&owners, &raw, &by_name, resolver, &definitions);
        project_fields(&mut index.fields, &owners, resolver);
        index.replay_initial_bindings(&owners, &ordered, resolver, &definitions);
        index.run_fixed_point_iteration(
            &owners,
            &raw,
            &ordered,
            &mut field_events,
            resolver,
            &definitions,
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

    fn evaluate_scope_bindings<'raw>(
        &mut self,
        owners: &[&'a Node],
        raw: &'raw HashMap<&'a str, ScopeFacts<'a>>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) -> HashMap<&'a str, Vec<(BindingEvent<'raw, 'a>, usize)>> {
        let mut ordered = HashMap::with_capacity(owners.len());
        for owner in owners {
            let facts = &raw[owner.id.as_str()];
            let mut bindings = collect_binding_events(owner, facts, resolver.value_flow(owner));
            bindings.sort_by_key(|binding| binding.position);
            let mut events = Vec::with_capacity(bindings.len());
            for binding in bindings {
                if matches!(binding.value, ValueExpr::CallbackParam { .. })
                    && self
                        .scopes
                        .get(owner.id.as_str())
                        .and_then(|scope| scope.bindings.get(binding.name))
                        .is_some_and(|list| {
                            list.iter()
                                .any(|existing| !matches!(existing.target, TypeTarget::Unknown))
                        })
                {
                    continue;
                }
                let target = self.evaluate_single_binding(owner, binding, resolver, definitions);
                if let Some(until) = guard_range_end(binding.value) {
                    // A call that proves no type leaves the argument's reaching type in force.
                    if !matches!(target, TypeTarget::Unknown) {
                        let proofs = self.proofs.entry(owner.id.as_str()).or_default();
                        proofs.entry(binding.name).or_default().push(GuardProof {
                            position: binding.position,
                            until,
                            target,
                        });
                    }
                    continue;
                }
                self.record_collection_return(owner, binding, &target, resolver);
                let write = Binding {
                    position: binding.position,
                    target,
                    valid_until: match binding.value {
                        ValueExpr::LoopElement { body_end, .. }
                        | ValueExpr::Scoped { body_end, .. } => Some(*body_end),
                        _ => None,
                    },
                    restores_previous: crate::languages::by_id(owner.language.as_str())
                        .is_none_or(|profile| profile.linker().scoped_binding_restores())
                        && matches!(binding.value, ValueExpr::Scoped { .. }),
                    immutable_initializer: binding.immutable_initializer,
                };
                let event_index = self
                    .scopes
                    .get_mut(owner.id.as_str())
                    .expect("scope indexed")
                    .record_write(
                        binding.name,
                        write,
                        matches!(binding.value, ValueExpr::CallbackParam { .. }),
                    );
                events.push((binding, event_index));
            }
            ordered.insert(owner.id.as_str(), events);
        }
        ordered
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
        let evaluate = |value: &ValueExpr| {
            let definitions = Some(definitions);
            self.evaluate_tracked(owner, value, binding.position, resolver, definitions, trace)
        };
        initializer_arms(owner, binding, resolver)
            .and_then(|arms| converged(arms, evaluate))
            .unwrap_or_else(|| evaluate(binding.value))
    }

    fn record_collection_return(
        &mut self,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        target: &TypeTarget<'a>,
        resolver: &impl SemanticResolver<'a>,
    ) {
        if !crate::languages::by_id(owner.language.as_str())
            .is_some_and(|profile| profile.linker().collection_return(target))
        {
            return;
        }
        let call = match binding.value {
            ValueExpr::Call { callee, .. } => Some((callee.as_str(), false)),
            ValueExpr::Await { value } => match value.as_ref() {
                ValueExpr::Call { callee, .. } => Some((callee.as_str(), true)),
                _ => None,
            },
            _ => None,
        };
        let Some((callee, awaited)) = call else {
            return;
        };
        let callable =
            self.callable_expression_tracked(owner, callee, binding.position, resolver, None);
        let return_elements = if awaited {
            &self.async_return_collection_elements
        } else {
            &self.return_collection_elements
        };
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
        if let Some(element) = callable
            .and_then(|callable| return_elements.get(callable.id.as_str()))
            .cloned()
        {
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
    }

    fn evaluate_field_facts<'raw>(
        &mut self,
        owners: &[&'a Node],
        raw: &'raw HashMap<&'a str, ScopeFacts<'a>>,
        by_name: &NamedNodes<'a>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) -> Vec<(
        &'a Node,
        &'a Node,
        &'raw crate::semantic::types::model::FieldFact,
        TypeTarget<'a>,
    )> {
        let mut field_events = Vec::new();
        for owner in owners {
            if raw[owner.id.as_str()].fields.is_empty() {
                continue;
            }
            let Some(class) = field_owner(owner, by_name, resolver) else {
                continue;
            };
            for field in &raw[owner.id.as_str()].fields {
                let target = if field.conditional || self.scopes[owner.id.as_str()].invalid {
                    TypeTarget::Unknown
                } else {
                    self.evaluate(
                        owner,
                        &field.value,
                        field.position,
                        resolver,
                        Some(definitions),
                    )
                };
                let entry = self
                    .fields
                    .entry(class.id.as_str())
                    .or_default()
                    .entry(field.name.clone())
                    .or_insert_with(|| target.clone());
                *entry = entry.merge(&target);
                field_events.push((*owner, class, field, target));
            }
        }
        field_events
    }

    fn replay_initial_bindings(
        &mut self,
        owners: &[&'a Node],
        ordered: &HashMap<&'a str, Vec<(BindingEvent<'_, 'a>, usize)>>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) {
        for owner in owners {
            if self.scopes[owner.id.as_str()].invalid {
                continue;
            }
            for (binding, event_index) in &ordered[owner.id.as_str()] {
                let writes = &self.scopes[owner.id.as_str()].bindings[binding.name];
                let (missing_prior, prev_target) = self.prior_binding_target(owner, *binding, None);
                let updated = if duplicate_position(writes, *event_index) || missing_prior {
                    TypeTarget::Unknown
                } else if flow_dependent(binding.value) {
                    let evaluated =
                        self.evaluate_binding(owner, *binding, resolver, definitions, None);
                    finalize_binding_target(owner, prev_target, evaluated)
                } else {
                    continue;
                };
                self.scopes
                    .get_mut(owner.id.as_str())
                    .expect("scope indexed")
                    .bindings
                    .get_mut(binding.name)
                    .expect("binding indexed")[*event_index]
                    .target = updated;
            }
        }
    }

    fn run_fixed_point_iteration(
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
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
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
        for iteration in 0..alias_depth.min(8) {
            if !self.step_inferred_returns(
                &inferred,
                &mut inferred_reads,
                &mut epochs,
                iteration,
                resolver,
                definitions,
            ) {
                break;
            }
            self.step_replay_bindings(
                &replay_events,
                &mut replay_reads,
                &mut epochs,
                resolver,
                definitions,
            );
            self.step_field_events(
                owners,
                field_events,
                &mut field_reads,
                &mut epochs,
                resolver,
                definitions,
            );
        }
    }

    fn step_inferred_returns(
        &mut self,
        inferred: &[(&'a Node, &ValueExpr, SourcePosition)],
        inferred_reads: &mut [Option<ReadEpochs<'a>>],
        epochs: &mut Epochs<'a>,
        iteration: usize,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) -> bool {
        let mut changed = false;
        for ((owner, value, position), reads) in inferred.iter().zip(inferred_reads) {
            if iteration > 0 && !flow_dependent(value) {
                continue;
            }
            if reads.as_ref().is_some_and(|reads| !reads.dirty(epochs)) {
                continue;
            }
            let target = if flow_dependent(value) {
                let trace = ReadTrace::new(epochs, reads.take().unwrap_or_default());
                let target = self.evaluate_tracked(
                    owner,
                    value,
                    *position,
                    resolver,
                    Some(definitions),
                    Some(&trace),
                );
                *reads = Some(trace.reads.into_inner());
                target
            } else {
                self.evaluate(owner, value, *position, resolver, Some(definitions))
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

    fn step_replay_bindings(
        &mut self,
        replay_events: &[(&'a Node, BindingEvent<'_, 'a>, usize)],
        replay_reads: &mut [Option<ReadEpochs<'a>>],
        epochs: &mut Epochs<'a>,
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) {
        for ((owner, binding, event_index), reads) in replay_events.iter().zip(replay_reads) {
            if reads.as_ref().is_some_and(|reads| !reads.dirty(epochs)) {
                continue;
            }
            let writes = &self.scopes[owner.id.as_str()].bindings[binding.name];
            let trace = ReadTrace::new(epochs, reads.take().unwrap_or_default());
            let target = if duplicate_position(writes, *event_index) {
                TypeTarget::Unknown
            } else {
                let (missing_prior, prev_target) =
                    self.prior_binding_target(owner, *binding, Some(&trace));
                if missing_prior {
                    TypeTarget::Unknown
                } else {
                    let trace_ref = Some(&trace);
                    let evaluated =
                        self.evaluate_binding(owner, *binding, resolver, definitions, trace_ref);
                    finalize_binding_target(owner, prev_target, evaluated)
                }
            };
            *reads = Some(trace.reads.into_inner());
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
            }
        }
    }

    fn step_field_events(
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
        resolver: &impl SemanticResolver<'a>,
        definitions: &Definitions<'a>,
    ) {
        let mut field_targets_changed = false;
        for ((owner, _, field, target), reads) in field_events.iter_mut().zip(field_reads) {
            if !field.conditional
                && !self.scopes[owner.id.as_str()].invalid
                && flow_dependent(&field.value)
                && reads.as_ref().is_none_or(|reads| reads.dirty(epochs))
            {
                let trace = ReadTrace::new(epochs, reads.take().unwrap_or_default());
                let updated = self.evaluate_tracked(
                    owner,
                    &field.value,
                    field.position,
                    resolver,
                    Some(definitions),
                    Some(&trace),
                );
                *reads = Some(trace.reads.into_inner());
                if !same_target(target, &updated) {
                    *target = updated;
                    field_targets_changed = true;
                }
            }
        }
        if !field_targets_changed {
            return;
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
        project_fields(&mut fields, owners, resolver);
        if !same_fields(&self.fields, &fields) {
            epochs.bump_fields();
        }
        self.fields = fields;
    }
}
