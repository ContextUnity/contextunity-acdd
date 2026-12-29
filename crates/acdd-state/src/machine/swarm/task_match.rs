//! Pure static check that every spec task matches exactly one workflow `swarm:` container over `spec.tasks`.

use super::{collect_gate_ids, resolve_swarm_over_with_origin, spec_to_json};
use crate::machine::inputs::effective_task_tags;
use crate::workflow::schema::GateDef;
use crate::workflow::when::{SpecWhenView, WhenEvalContext, WhenExpr, WhenPayloadView};
use crate::workflow::ResolvedWorkflow;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::SwarmDef;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn static_when_matches(
    when: Option<&str>,
    eff_tags: &[String],
    spec_json: Option<&Value>,
    item_json: Option<&Value>,
    allowed_tags: &BTreeSet<String>,
    known_gates: &BTreeSet<String>,
) -> Result<(bool, bool), AcddError> {
    let Some(raw) = when else {
        return Ok((true, false));
    };
    let expr = WhenExpr::parse(raw)?;
    expr.validate_with_gates(allowed_tags, known_gates, "when")?;
    if expr.references_runtime_namespace() && !(item_json.is_some() && expr.references_item()) {
        return Ok((true, true));
    }
    let ctx = WhenEvalContext {
        tags: eff_tags,
        spec: spec_json.map(SpecWhenView),
        item: item_json.map(WhenPayloadView),
        ..Default::default()
    };
    Ok((expr.eval_with(&ctx), false))
}

type SpecTasksSwarm<'a> = (&'a GateDef, &'a SwarmDef<GateDef>, BTreeSet<String>);

/// Fail closed unless each task of `spec` matches exactly one `swarm:` block of `profile` (or none exist).
pub(crate) fn validate_task_swarm_matches(
    spec: &acdd_core::spec::SpecDocument,
    profile: &ResolvedWorkflow,
) -> Result<(), AcddError> {
    let mut known_gates = BTreeSet::new();
    collect_gate_ids(&profile.gates, &mut known_gates);
    known_gates.extend(profile.proofs.keys().cloned());
    let spec_json = spec_to_json(spec);
    let empty_gates = BTreeMap::new();
    let mut spec_tasks_swarms = Vec::new();
    for item in &profile.gates {
        let Some(ref sw) = item.swarm else { continue };
        let resolved =
            resolve_swarm_over_with_origin(&sw.over, Some(&spec_json), None, &empty_gates)?;
        if resolved.from_spec_tasks {
            spec_tasks_swarms.push((item, sw, resolved.items.into_iter().map(|i| i.id).collect()));
        }
    }

    for task in &spec.tasks {
        let eff_tags = effective_task_tags(&task.tags, &profile.tags)?;
        let item_json = spec_json
            .get("tasks")
            .and_then(|t| t.get(task.task_ref.as_str()));
        validate_task_swarm_match(
            (task.task_ref.as_str(), &eff_tags, &spec_json, item_json),
            profile,
            &known_gates,
            &spec_tasks_swarms,
        )?;
    }
    Ok(())
}

fn validate_task_swarm_match(
    (task_ref, eff_tags, spec_json, item_json): (&str, &[String], &Value, Option<&Value>),
    profile: &ResolvedWorkflow,
    known_gates: &BTreeSet<String>,
    spec_tasks_swarms: &[SpecTasksSwarm<'_>],
) -> Result<(), AcddError> {
    let mut matched_blocks = 0usize;
    let mut any_runtime_block = false;
    for (item, sw, item_ids) in spec_tasks_swarms {
        if !item_ids.contains(task_ref) {
            continue;
        }
        let (block_matches, is_runtime) = static_when_matches(
            item.when.as_deref(),
            eff_tags,
            Some(spec_json),
            item_json,
            &profile.tags,
            known_gates,
        )?;
        any_runtime_block |= is_runtime;
        if !block_matches {
            continue;
        }
        matched_blocks += 1;
        for g in &sw.gates {
            static_when_matches(
                g.when.as_deref(),
                eff_tags,
                Some(spec_json),
                item_json,
                &profile.tags,
                known_gates,
            )?;
        }
    }
    if !spec_tasks_swarms.is_empty()
        && ((matched_blocks == 0) || (matched_blocks > 1 && !any_runtime_block))
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "task '{task_ref}' matched {matched_blocks} 'swarm:' containers in workflow '{}' (expected 1)",
                profile.workflow_id
            ),
        ));
    }
    Ok(())
}
