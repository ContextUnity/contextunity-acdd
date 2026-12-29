//! Working gate model for `inherit` resolution: gate trees tracking explicit `tools:` presence,
//! `gates` replace construction, and `gates_patch` delete, relative insert, and in-place merge.

use super::super::schema::{
    GateDef, GateTemplate, PatchField, RawGateDef, RawGateItem, RawSwarmDef,
};
use acdd_core::contracts::ids::GateId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::{SwarmDef, SwarmSupervisorDef, WithSource};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub(super) struct WorkingGate {
    pub(super) gate: GateDef,
    pub(super) has_explicit_tools: bool,
    pub(super) has_explicit_max_attempts: bool,
    pub(super) pending_tools_add: Vec<String>,
    pub(super) pending_tools_remove: Vec<String>,
    pub(super) pending_template_gates_patch: Vec<RawGateItem>,
    pub(super) children: Vec<WorkingGate>,
    pub(super) swarm_children: Option<WorkingSwarm>,
}

#[derive(Debug, Clone)]
pub(super) struct WorkingSwarm {
    pub(super) over: WithSource,
    pub(super) gates: Vec<WorkingGate>,
    pub(super) max_concurrency: Option<usize>,
    pub(super) supervisor: Option<SwarmSupervisorDef>,
}

impl WorkingSwarm {
    /// Applies a raw swarm patch (`over`, `gates`, `max_concurrency`, `supervisor`) in place.
    fn patch(&mut self, raw_sw: RawSwarmDef) -> Result<(), AcddError> {
        if let PatchField::Set(o) = raw_sw.over {
            self.over = o;
        }
        match raw_sw.gates {
            PatchField::Unset => {}
            PatchField::Clear => self.gates.clear(),
            PatchField::Set(items) => apply_gates_patch(&mut self.gates, items)?,
        }
        raw_sw
            .max_concurrency
            .apply_to_option(&mut self.max_concurrency, |v| *v);
        raw_sw
            .supervisor
            .apply_to_option(&mut self.supervisor, Clone::clone);
        Ok(())
    }
}

impl WorkingGate {
    /// Nested gate lists owned by this gate: plain children and swarm children.
    pub(super) fn nested_gate_lists_mut(&mut self) -> impl Iterator<Item = &mut [WorkingGate]> {
        [
            Some(self.children.as_mut_slice()),
            self.swarm_children.as_mut().map(|s| s.gates.as_mut_slice()),
        ]
        .into_iter()
        .flatten()
    }

    pub(super) fn child_gates_mut(&mut self) -> &mut Vec<WorkingGate> {
        if let Some(ref mut sw) = self.swarm_children {
            &mut sw.gates
        } else {
            &mut self.children
        }
    }

    pub(super) fn finalize(self, default_tools: &[String]) -> GateDef {
        let Self {
            gate,
            has_explicit_tools,
            pending_tools_add,
            pending_tools_remove,
            children,
            swarm_children,
            ..
        } = self;
        let mut removed_for_validation = gate.tools_removed_for_validation;
        let tools = if has_explicit_tools
            || !pending_tools_add.is_empty()
            || !pending_tools_remove.is_empty()
        {
            let mut effective_tools = if has_explicit_tools {
                gate.tools.unwrap_or_default()
            } else {
                default_tools.to_vec()
            };
            for tool in pending_tools_add {
                if !effective_tools.contains(&tool) {
                    effective_tools.push(tool);
                }
            }
            if !pending_tools_remove.is_empty() {
                effective_tools.retain(|t| !pending_tools_remove.contains(t));
                removed_for_validation.extend(pending_tools_remove);
            }
            (has_explicit_tools || effective_tools != default_tools).then_some(effective_tools)
        } else {
            None
        };
        GateDef {
            tools,
            tools_removed_for_validation: removed_for_validation,
            gates: children
                .into_iter()
                .map(|c| c.finalize(default_tools))
                .collect(),
            swarm: swarm_children.map(|s| SwarmDef {
                over: s.over,
                gates: s
                    .gates
                    .into_iter()
                    .map(|c| c.finalize(default_tools))
                    .collect(),
                max_concurrency: s.max_concurrency,
                supervisor: s.supervisor,
            }),
            ..gate
        }
    }
}

pub(super) fn build_gates_replace(items: Vec<RawGateItem>) -> Result<Vec<WorkingGate>, AcddError> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            RawGateItem::Delete(sel) => {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("gate deletion '{sel}: null' is only allowed inside 'gates_patch'"),
                ));
            }
            RawGateItem::Gate(raw) => {
                if raw.after.is_some() || raw.before.is_some() {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        "'after'/'before' gate positioning is only allowed inside 'gates_patch'",
                    ));
                }
                if raw.id.as_deref().is_some_and(|id| id.contains('.')) {
                    return Err(AcddError::new(
                        ErrorCode::WorkflowSchemaInvalid,
                        format!(
                            "dotted gate cursor '{}' is only allowed inside 'gates_patch'",
                            raw.id.as_deref().unwrap_or_default()
                        ),
                    ));
                }
                out.push(raw_to_working_gate(*raw)?);
            }
        }
    }
    Ok(out)
}

fn build_working_swarm_from_raw(
    gate_id: &str,
    raw_sw: RawSwarmDef,
) -> Result<WorkingSwarm, AcddError> {
    let PatchField::Set(over) = raw_sw.over else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate '{gate_id}': swarm.over is required"),
        ));
    };
    let gates = match raw_sw.gates {
        PatchField::Set(items) => build_gates_replace(items)?,
        PatchField::Unset | PatchField::Clear => Vec::new(),
    };
    let max_concurrency = match raw_sw.max_concurrency {
        PatchField::Set(n) => Some(n),
        PatchField::Unset | PatchField::Clear => None,
    };
    let supervisor = match raw_sw.supervisor {
        PatchField::Set(s) => Some(s),
        PatchField::Unset | PatchField::Clear => None,
    };
    Ok(WorkingSwarm {
        over,
        gates,
        max_concurrency,
        supervisor,
    })
}

pub(super) fn raw_to_working_gate(raw: RawGateDef) -> Result<WorkingGate, AcddError> {
    let mut gate = GateDef::default();
    if let Some(id) = raw.id.as_deref() {
        GateId::new(id)?;
        gate.id = id.to_owned();
    }
    let has_explicit_tools = !matches!(raw.tools, PatchField::Unset);
    let has_explicit_max_attempts = matches!(raw.max_attempts, PatchField::Set(_));
    let has_template = matches!(raw.use_template, PatchField::Set(_));
    gate.apply_patch_fields(&raw)?;
    let (children, pending_template_gates_patch) = match raw.gates {
        PatchField::Set(items) if has_template => (Vec::new(), items),
        PatchField::Set(items) => (build_gates_replace(items)?, Vec::new()),
        PatchField::Unset | PatchField::Clear => (Vec::new(), Vec::new()),
    };
    let swarm_children = raw
        .swarm
        .map(|sw| build_working_swarm_from_raw(&gate.id, sw))
        .transpose()?;
    if gate.id.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "every gate entry must declare 'id'",
        ));
    }
    Ok(WorkingGate {
        gate,
        has_explicit_tools,
        has_explicit_max_attempts,
        pending_tools_add: raw.tools_add,
        pending_tools_remove: raw.tools_remove,
        pending_template_gates_patch,
        children,
        swarm_children,
    })
}

pub(super) fn apply_gates_patch(
    target: &mut Vec<WorkingGate>,
    items: Vec<RawGateItem>,
) -> Result<(), AcddError> {
    for item in items {
        match item {
            RawGateItem::Delete(selector) => delete_gate_by_selector(target, &selector)?,
            RawGateItem::Gate(raw) => apply_gate_patch_entry(target, *raw)?,
        }
    }
    Ok(())
}

fn parse_gate_path(raw: &str) -> Result<Vec<GateId>, AcddError> {
    if raw.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "gate path cannot be empty",
        ));
    }
    raw.split('.')
        .map(|seg| GateId::new(seg).map_err(AcddError::from))
        .collect()
}

fn descend_parent_mut<'a>(
    target: &'a mut Vec<WorkingGate>,
    parents: &[GateId],
    not_found: impl Fn(&GateId) -> AcddError,
) -> Result<&'a mut Vec<WorkingGate>, AcddError> {
    let mut cur = target;
    for head in parents {
        let matched = cur
            .iter_mut()
            .find(|g| g.gate.id == head.as_str())
            .ok_or_else(|| not_found(head))?;
        cur = matched.child_gates_mut();
    }
    Ok(cur)
}

fn apply_gate_patch_entry(target: &mut Vec<WorkingGate>, raw: RawGateDef) -> Result<(), AcddError> {
    if raw.after.is_some() && raw.before.is_some() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "gate patch entry cannot specify both 'after' and 'before'",
        ));
    }
    if let Some(anchor) = raw.after.clone() {
        let path = parse_gate_path(&anchor)?;
        return insert_gate_relative(target, raw, &anchor, &path, true);
    }
    if let Some(anchor) = raw.before.clone() {
        let path = parse_gate_path(&anchor)?;
        return insert_gate_relative(target, raw, &anchor, &path, false);
    }
    let Some(id_or_cursor) = raw.id.clone() else {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "gate patch entry must declare 'id'",
        ));
    };
    let path = parse_gate_path(&id_or_cursor)?;
    let (leaf, parents) = path.split_last().expect("non-empty gate path");
    let container = descend_parent_mut(target, parents, |head| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("patch target gate '{id_or_cursor}' not found (missing container '{head}')"),
        )
    })?;
    let mut nested = raw;
    nested.id = Some(leaf.as_str().to_owned());
    let matched = container
        .iter_mut()
        .find(|g| g.gate.id == leaf.as_str())
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "patch target gate '{id_or_cursor}' does not exist in inherited profile; use 'after:'/'before:' to insert a new gate"
                ),
            )
        })?;
    matched.patch_existing(nested)
}

fn delete_gate_by_selector(target: &mut Vec<WorkingGate>, selector: &str) -> Result<(), AcddError> {
    let path = parse_gate_path(selector)?;
    let (leaf, parents) = path.split_last().expect("non-empty gate path");
    let container = descend_parent_mut(target, parents, |_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate deletion target '{selector}' not found"),
        )
    })?;

    let before_len = container.len();
    container.retain(|g| g.gate.id != leaf.as_str());
    if container.len() == before_len {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("gate deletion target '{selector}' does not exist"),
        ));
    }
    Ok(())
}

fn insert_gate_relative(
    target: &mut Vec<WorkingGate>,
    raw: RawGateDef,
    anchor: &str,
    path: &[GateId],
    insert_after: bool,
) -> Result<(), AcddError> {
    let raw = RawGateDef {
        after: None,
        before: None,
        ..raw
    };
    let (leaf, parents) = path.split_last().expect("non-empty gate path");
    let container = descend_parent_mut(target, parents, |_| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("insertion anchor '{anchor}' not found"),
        )
    })?;

    if raw.id.as_deref().is_some_and(|id| id.contains('.')) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "inserted gate id '{}' cannot contain '.'",
                raw.id.as_deref().unwrap_or_default()
            ),
        ));
    }

    let pos = container
        .iter()
        .position(|g| g.gate.id == leaf.as_str())
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("insertion anchor gate '{anchor}' does not exist"),
            )
        })?;

    let new_gate = raw_to_working_gate(raw)?;
    if !new_gate.gate.id.is_empty() && container.iter().any(|g| g.gate.id == new_gate.gate.id) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "inserted gate '{}' already exists at target level",
                new_gate.gate.id
            ),
        ));
    }
    let idx = if insert_after { pos + 1 } else { pos };
    container.insert(idx, new_gate);
    Ok(())
}

impl WorkingGate {
    fn patch_existing(&mut self, raw: RawGateDef) -> Result<(), AcddError> {
        if !matches!(raw.tools, PatchField::Unset) {
            self.has_explicit_tools = true;
            self.pending_tools_add.clear();
            self.pending_tools_remove.clear();
        }
        match raw.max_attempts {
            PatchField::Unset => {}
            PatchField::Clear => self.has_explicit_max_attempts = false,
            PatchField::Set(_) => self.has_explicit_max_attempts = true,
        }
        self.gate.apply_patch_fields(&raw)?;
        if self.gate.use_template.is_none() {
            self.pending_template_gates_patch.clear();
        }
        match raw.gates {
            PatchField::Unset => {}
            PatchField::Clear => {
                self.children.clear();
                self.pending_template_gates_patch.clear();
            }
            PatchField::Set(items) => {
                if self.gate.use_template.is_some() && self.children.is_empty() {
                    self.pending_template_gates_patch.extend(items);
                } else {
                    apply_gates_patch(&mut self.children, items)?;
                }
            }
        }
        self.merge_pending_tools(raw.tools_add, raw.tools_remove);
        if let Some(raw_sw) = raw.swarm {
            self.patch_swarm(raw_sw)?;
        }
        Ok(())
    }

    fn merge_pending_tools(&mut self, add: Vec<String>, remove: Vec<String>) {
        for item in add {
            self.pending_tools_remove.retain(|r| r != &item);
            if !self.pending_tools_add.contains(&item) {
                self.pending_tools_add.push(item);
            }
        }
        for item in remove {
            self.pending_tools_add.retain(|a| a != &item);
            if !self.pending_tools_remove.contains(&item) {
                self.pending_tools_remove.push(item);
            }
        }
    }

    fn patch_swarm(&mut self, raw_sw: RawSwarmDef) -> Result<(), AcddError> {
        let Some(sw) = &mut self.swarm_children else {
            self.swarm_children = Some(build_working_swarm_from_raw(&self.gate.id, raw_sw)?);
            return Ok(());
        };
        sw.patch(raw_sw)
    }

    fn expand_template(
        &mut self,
        tpl_name: String,
        templates: &BTreeMap<String, GateTemplate>,
        stack: &mut Vec<String>,
    ) -> Result<(), AcddError> {
        if stack.contains(&tpl_name) {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("cyclic gate_templates expansion detected at '{tpl_name}'"),
            ));
        }
        let tpl = templates.get(&tpl_name).ok_or_else(|| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "gate '{}' references unknown gate_template '{}'",
                    self.gate.id, tpl_name
                ),
            )
        })?;
        stack.push(tpl_name);
        let mut tpl_children: Vec<WorkingGate> = tpl
            .gates
            .iter()
            .cloned()
            .map(raw_to_working_gate)
            .collect::<Result<Vec<_>, _>>()?;
        for child in &mut tpl_children {
            child
                .gate
                .apply_template_defaults(tpl, child.has_explicit_max_attempts);
        }
        expand_gate_list(&mut tpl_children, templates, stack)?;
        let inline_patch = std::mem::take(&mut self.pending_template_gates_patch);
        if self.children.is_empty() {
            if !inline_patch.is_empty() {
                if tpl_children.is_empty() {
                    tpl_children = build_gates_replace(inline_patch)?;
                } else {
                    apply_gates_patch(&mut tpl_children, inline_patch)?;
                }
            }
            self.children = tpl_children;
        } else {
            let mut merged = tpl_children;
            let existing = std::mem::take(&mut self.children);
            for child in existing {
                if let Some(pos) = merged.iter().position(|g| g.gate.id == child.gate.id) {
                    merged[pos] = child;
                } else {
                    merged.push(child);
                }
            }
            if !inline_patch.is_empty() {
                apply_gates_patch(&mut merged, inline_patch)?;
            }
            self.children = merged;
        }
        self.gate
            .apply_template_defaults(tpl, self.has_explicit_max_attempts);
        stack.pop();
        Ok(())
    }
}

pub(super) fn expand_gate_list(
    gates: &mut [WorkingGate],
    templates: &BTreeMap<String, GateTemplate>,
    stack: &mut Vec<String>,
) -> Result<(), AcddError> {
    for gate in gates.iter_mut() {
        if let Some(tpl_name) = gate.gate.use_template.clone() {
            gate.expand_template(tpl_name, templates, stack)?;
        }
        for nested in gate.nested_gate_lists_mut() {
            expand_gate_list(nested, templates, stack)?;
        }
    }
    Ok(())
}
