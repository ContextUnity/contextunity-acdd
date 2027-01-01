mod events;
use events::{
    build_definitions, collect_binding_events, collect_inferred_returns, collect_replay_groups,
    converged, guard_range_end, index_nodes_by_name, initializer_arms, project_fields,
    scope_metadata, sort_owners, ReplayGroup, ScopeMetadata, WaveCtx,
};

use super::lookup::{
    finalize_binding_target, GuardProof, IndexAccess, LocalScopeOverlay, ValueFlowIndex,
    WaveOverlay,
};
use super::scope_init::{field_owner, initialize_scope};
use super::types::{
    duplicate_position, flow_dependent, same_fields, same_target, Binding, BindingEvent,
    Definitions, Epochs, NamedNodes, ReadEpochs, ReadTrace, ScopeFacts, SemanticLimits,
    SemanticResolver, TypeTarget,
};

use crate::linker::profile::ProfileLinker;
use crate::models::interner::{LinkerInterner, SymbolId};
use crate::models::{Facts, Node};
use crate::semantic::types::{model::ValueExpr, primitives::SourcePosition};
use hashbrown::HashMap;
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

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

    fn run_overlay_wave<T: Sync, R: Send>(
        &mut self,
        items: &[T],
        parallel: bool,
        eval: impl Fn(&Arc<Self>, &T) -> R + Sync,
    ) -> Vec<R> {
        let shared = Arc::new(std::mem::replace(self, Self::new_empty(0, self.limits)));
        let results = map_wave(items, parallel, |item| eval(&shared, item));
        *self = Arc::try_unwrap(shared)
            .ok()
            .expect("all wave workers dropped shared index");
        results
    }

    fn merge_local_overlay(&mut self, local: LocalScopeOverlay<'a>) {
        self.scopes.extend(local.scopes);
        for (owner_id, names) in local.proofs {
            let dst = self.proofs.entry(owner_id).or_default();
            for (name, proofs) in names {
                dst.entry(name).or_default().extend(proofs);
            }
        }
        for (owner_id, names) in local.collection_elements {
            let dst = self.collection_elements.entry(owner_id).or_default();
            for (name, elements) in names {
                dst.entry(name).or_default().extend(elements);
            }
        }
    }

    fn evaluate_owner_bindings<'raw, R: SemanticResolver<'a>>(
        overlay: &mut WaveOverlay<'a>,
        owner: &'a Node,
        facts: &'raw ScopeFacts<'a>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> Vec<(BindingEvent<'raw, 'a>, usize)> {
        let mut bindings = collect_binding_events(owner, facts, ctx.resolver.value_flow(owner));
        bindings.sort_by_key(|binding| binding.position);
        let mut events = Vec::with_capacity(bindings.len());
        for binding in bindings {
            let view: &dyn IndexAccess<'a> = overlay;
            if has_known_callback_param(view, owner, binding) {
                continue;
            }
            let target =
                evaluate_single_binding(view, owner, binding, ctx.resolver, ctx.definitions);
            if let Some(until) = guard_range_end(binding.value) {
                // A call that proves no type leaves the argument's reaching type in force.
                if !matches!(target, TypeTarget::Unknown) {
                    overlay.local.record_proof(
                        owner.id.as_str(),
                        binding.name,
                        GuardProof {
                            position: binding.position,
                            until,
                            target,
                        },
                    );
                }
                continue;
            }
            if let Some(element) =
                resolve_collection_return_element(view, owner, binding, &target, ctx.resolver)
            {
                overlay
                    .local
                    .record_collection_element(&overlay.base, owner, binding, element);
            }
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
            let event_index = overlay
                .local
                .scope_mut(&overlay.base, owner.id.as_str())
                .record_write(
                    binding.name,
                    write,
                    matches!(binding.value, ValueExpr::CallbackParam { .. }),
                );
            events.push((binding, event_index));
        }
        events
    }

    fn evaluate_scope_bindings<'raw, R: SemanticResolver<'a>>(
        &mut self,
        file_groups: &[&[&'a Node]],
        raw: &'raw HashMap<&'a str, ScopeFacts<'a>>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> HashMap<&'a str, Vec<(BindingEvent<'raw, 'a>, usize)>> {
        let evaluated_groups = self.run_overlay_wave(file_groups, ctx.parallel, |shared, group| {
            let mut overlay = WaveOverlay::new(Arc::clone(shared));
            let file_events = group
                .iter()
                .map(|&owner| {
                    let events = Self::evaluate_owner_bindings(
                        &mut overlay,
                        owner,
                        &raw[owner.id.as_str()],
                        ctx,
                    );
                    (owner.id.as_str(), events)
                })
                .collect::<Vec<_>>();
            (overlay.local, file_events)
        });
        let total_owners = file_groups.iter().map(|group| group.len()).sum();
        let mut ordered = HashMap::with_capacity(total_owners);
        for (local, file_events) in evaluated_groups {
            self.merge_local_overlay(local);
            for (owner_id, events) in file_events {
                ordered.insert(owner_id, events);
            }
        }
        ordered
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

    fn apply_binding_update(
        overlay: &mut WaveOverlay<'a>,
        owner: &'a Node,
        binding: BindingEvent<'_, 'a>,
        event_index: usize,
        target: TypeTarget<'a>,
        collection_element: Option<TypeTarget<'a>>,
    ) -> bool {
        let current = &(&*overlay as &dyn IndexAccess<'a>)
            .scope(owner.id.as_str())
            .expect("scope indexed")
            .bindings[binding.name][event_index]
            .target;
        let slot_changed = !same_target(current, &target);
        if let Some(element) = collection_element {
            overlay
                .local
                .record_collection_element(&overlay.base, owner, binding, element);
        }
        if slot_changed {
            overlay
                .local
                .scope_mut(&overlay.base, owner.id.as_str())
                .bindings
                .get_mut(binding.name)
                .expect("binding indexed")[event_index]
                .target = target;
        }
        slot_changed
    }

    fn replay_owner_bindings<'raw, R: SemanticResolver<'a>>(
        overlay: &mut WaveOverlay<'a>,
        owner: &'a Node,
        events: &[(BindingEvent<'raw, 'a>, usize)],
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        if overlay.base.scopes[owner.id.as_str()].invalid {
            return false;
        }
        let mut changed = false;
        for &(binding, event_index) in events {
            let view: &dyn IndexAccess<'a> = overlay;
            let writes = &view
                .scope(owner.id.as_str())
                .expect("scope indexed")
                .bindings[binding.name];
            let (missing_prior, prev_target) = prior_binding_target(view, owner, binding, None);
            let updated = if duplicate_position(writes, event_index) || missing_prior {
                TypeTarget::Unknown
            } else if flow_dependent(binding.value) || prev_target.is_some() {
                let evaluated =
                    evaluate_binding(view, owner, binding, ctx.resolver, ctx.definitions, None);
                finalize_binding_target(owner, prev_target, evaluated)
            } else {
                continue;
            };
            let collection_element =
                resolve_collection_return_element(view, owner, binding, &updated, ctx.resolver);
            changed |= Self::apply_binding_update(
                overlay,
                owner,
                binding,
                event_index,
                updated,
                collection_element,
            );
        }
        changed
    }

    fn replay_initial_bindings<R: SemanticResolver<'a>>(
        &mut self,
        file_groups: &[&[&'a Node]],
        ordered: &HashMap<&'a str, Vec<(BindingEvent<'_, 'a>, usize)>>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        let evaluated_groups = self.run_overlay_wave(file_groups, ctx.parallel, |shared, group| {
            let mut overlay = WaveOverlay::new(Arc::clone(shared));
            let mut changed = false;
            for &owner in *group {
                changed |= Self::replay_owner_bindings(
                    &mut overlay,
                    owner,
                    &ordered[owner.id.as_str()],
                    ctx,
                );
            }
            (overlay.local, changed)
        });
        let mut changed = false;
        for (local, file_changed) in evaluated_groups {
            self.merge_local_overlay(local);
            changed |= file_changed;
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
        let replay_groups = collect_replay_groups(owners, ordered, &self.scopes);
        let mut epochs = Epochs::default();
        let mut inferred_reads: Vec<Option<ReadEpochs<'a>>> =
            (0..inferred.len()).map(|_| None).collect();
        let mut replay_reads: Vec<Vec<Option<ReadEpochs<'a>>>> = replay_groups
            .iter()
            .map(|group| (0..group.len()).map(|_| None).collect())
            .collect();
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
                self.step_replay_bindings(&replay_groups, &mut replay_reads, &mut epochs, ctx)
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

    fn replay_binding_needs_eval(
        local: &LocalScopeOverlay<'a>,
        reads: Option<&ReadEpochs<'a>>,
        epochs: &Epochs<'a>,
    ) -> bool {
        let Some(reads) = reads else {
            return true;
        };
        if reads.dirty(epochs) {
            return true;
        }
        (!local.scopes.is_empty() || !local.collection_elements.is_empty())
            && reads.scopes.iter().any(|(id, _)| {
                local.scopes.contains_key(id) || local.collection_elements.contains_key(id)
            })
    }

    fn step_replay_file_group<R: SemanticResolver<'a>>(
        shared: &Arc<Self>,
        group: &ReplayGroup<'_, 'a>,
        group_reads: &mut [Option<ReadEpochs<'a>>],
        epoch_snapshot: &Epochs<'a>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> (LocalScopeOverlay<'a>, Vec<&'a str>) {
        let mut overlay = WaveOverlay::new(Arc::clone(shared));
        let mut changed_owners: Vec<&'a str> = Vec::new();
        for (&(owner, binding, event_index), reads) in group.iter().zip(group_reads.iter_mut()) {
            if !Self::replay_binding_needs_eval(&overlay.local, reads.as_ref(), epoch_snapshot) {
                continue;
            }
            let view: &dyn IndexAccess<'a> = &overlay;
            let writes = &view
                .scope(owner.id.as_str())
                .expect("scope indexed")
                .bindings[binding.name];
            let target = ReadTrace::trace_item(epoch_snapshot, reads, |trace| {
                if duplicate_position(writes, event_index) {
                    return TypeTarget::Unknown;
                }
                let (missing_prior, prev_target) =
                    prior_binding_target(view, owner, binding, Some(trace));
                if missing_prior {
                    return TypeTarget::Unknown;
                }
                let evaluated = evaluate_binding(
                    view,
                    owner,
                    binding,
                    ctx.resolver,
                    ctx.definitions,
                    Some(trace),
                );
                finalize_binding_target(owner, prev_target, evaluated)
            });
            let collection_element =
                resolve_collection_return_element(view, owner, binding, &target, ctx.resolver);
            if Self::apply_binding_update(
                &mut overlay,
                owner,
                binding,
                event_index,
                target,
                collection_element,
            ) && changed_owners.last().copied() != Some(owner.id.as_str())
            {
                changed_owners.push(owner.id.as_str());
            }
        }
        (overlay.local, changed_owners)
    }

    fn step_replay_bindings<R: SemanticResolver<'a>>(
        &mut self,
        replay_groups: &[ReplayGroup<'_, 'a>],
        replay_reads: &mut [Vec<Option<ReadEpochs<'a>>>],
        epochs: &mut Epochs<'a>,
        ctx: WaveCtx<'a, '_, R>,
    ) -> bool {
        let shared = Arc::new(std::mem::replace(self, Self::new_empty(0, self.limits)));
        let epoch_snapshot = &*epochs;
        let group_updates = map_tracked_wave(
            replay_groups,
            replay_reads,
            ctx.parallel,
            |group, group_reads| {
                Self::step_replay_file_group(&shared, group, group_reads, epoch_snapshot, ctx)
            },
        );
        *self = Arc::try_unwrap(shared)
            .ok()
            .expect("all wave workers dropped shared index");
        let mut changed = false;
        for (local, changed_owners) in group_updates {
            self.merge_local_overlay(local);
            for owner_id in changed_owners {
                epochs.bump_scope(owner_id);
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

fn has_known_callback_param<'a>(
    view: &(dyn IndexAccess<'a> + 'a),
    owner: &'a Node,
    binding: BindingEvent<'_, 'a>,
) -> bool {
    matches!(binding.value, ValueExpr::CallbackParam { .. })
        && view
            .scope(owner.id.as_str())
            .and_then(|scope| scope.bindings.get(binding.name))
            .is_some_and(|list| {
                list.iter()
                    .any(|existing| !matches!(existing.target, TypeTarget::Unknown))
            })
}

fn prior_binding_target<'a>(
    view: &(dyn IndexAccess<'a> + 'a),
    owner: &'a Node,
    binding: BindingEvent<'_, 'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> (bool, Option<TypeTarget<'a>>) {
    let loop_element = matches!(binding.value, ValueExpr::LoopElement { .. });
    let lexical_scoped = matches!(binding.value, ValueExpr::Scoped { .. });
    let conditional_rebind = binding.conditional && !loop_element && !lexical_scoped;
    let prev_target = conditional_rebind
        .then(|| {
            view.lookup_in(owner, binding.name, binding.position, trace, false)
                .cloned()
        })
        .flatten()
        .filter(|prev| !matches!(prev, TypeTarget::Unknown));
    (conditional_rebind && prev_target.is_none(), prev_target)
}

fn evaluate_single_binding<'a>(
    view: &(dyn IndexAccess<'a> + 'a),
    owner: &'a Node,
    binding: BindingEvent<'_, 'a>,
    resolver: &impl SemanticResolver<'a>,
    definitions: &Definitions<'a>,
) -> TypeTarget<'a> {
    let (missing_prior, prev_target) = prior_binding_target(view, owner, binding, None);
    if view
        .scope(owner.id.as_str())
        .is_none_or(|scope| scope.invalid)
        || missing_prior
    {
        return TypeTarget::Unknown;
    }
    let evaluated = evaluate_binding(view, owner, binding, resolver, definitions, None);
    finalize_binding_target(owner, prev_target, evaluated)
}

/// Evaluates a bound value; a conditional initializer takes the type all its arms share.
fn evaluate_binding<'a>(
    view: &(dyn IndexAccess<'a> + 'a),
    owner: &'a Node,
    binding: BindingEvent<'_, 'a>,
    resolver: &impl SemanticResolver<'a>,
    definitions: &Definitions<'a>,
    trace: Option<&ReadTrace<'a, '_>>,
) -> TypeTarget<'a> {
    trace_loop_element_scopes(view, owner, binding.value, trace);
    let evaluate = |value: &ValueExpr| {
        let definitions = Some(definitions);
        view.evaluate_tracked(owner, value, binding.position, resolver, definitions, trace)
    };
    initializer_arms(owner, binding, resolver)
        .and_then(|arms| converged(arms, evaluate))
        .unwrap_or_else(|| evaluate(binding.value))
}

fn trace_loop_element_scopes<'a>(
    view: &(dyn IndexAccess<'a> + 'a),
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
        if let Some((id, scope)) = view.scope_entry(owner.id.as_str()) {
            trace.scope(id);
            for parent in &scope.parents {
                trace.scope(parent);
            }
        }
    }
}

fn resolve_collection_return_element<'a>(
    view: &(dyn IndexAccess<'a> + 'a),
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
        view.callable_expression_tracked(owner, callee, binding.position, resolver, None)?;
    let base = view.base();
    let return_elements = if awaited {
        &base.async_return_collection_elements
    } else {
        &base.return_collection_elements
    };
    return_elements.get(callable.id.as_str()).cloned()
}
