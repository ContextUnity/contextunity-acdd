//! Ephemeral goal materialization and deterministic archive Markdown rendering.

use super::parse::{
    locate_item_blocks, parse_spec, parse_spec_with_collections, parse_yaml_mapping,
    LocatedItemBlock,
};
use super::types::{
    default_task_tags, ArchiveRenderInput, SpecCoreFrontmatter, SpecStatus, TaskSpec,
};
use crate::frontmatter::split_frontmatter_required;
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::{RunId, RunName, TaskRef};
use acdd_core::errors::{AcddError, ErrorCode};
use std::collections::BTreeMap;

/// Materialize an ephemeral `--goal` specification document with optional `### task: goal` emission.
///
/// Writes narrative goal text to frontmatter `goal:` and sets `spec: contract` explicitly.
pub fn materialize_ephemeral_goal_spec_with_options(
    run_id: &RunId,
    run_name: &RunName,
    goal: &str,
    workflow_id: &str,
    scope: &[String],
    tags: &[String],
    include_goal_task: bool,
) -> Result<String, AcddError> {
    let trimmed_goal = goal.trim();
    if trimmed_goal.is_empty() {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "ephemeral --goal text cannot be empty",
        ));
    }
    let title = format!("{run_name}: {trimmed_goal}");
    let fm = SpecCoreFrontmatter {
        id: format!("GOAL-{run_id}"),
        title: title.clone(),
        spec: Some("contract".to_owned()),
        goal: Some(trimmed_goal.to_owned()),
        doc_type: None,
        workflow: Some(workflow_id.to_owned()),
        status: SpecStatus::Active,
        cancellation_reason: None,
        depends_on: Vec::new(),
        linked_to: Vec::new(),
        closure: None,
        spec_deltas: Vec::new(),
    };
    let mut fm_val = serde_yaml::to_value(&fm).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("failed to serialize ephemeral spec frontmatter: {err}"),
        )
    })?;
    if !include_goal_task && !scope.is_empty() {
        if let serde_yaml::Value::Mapping(ref mut map) = fm_val {
            map.insert(
                serde_yaml::Value::String("owners".to_owned()),
                serde_yaml::to_value(scope).map_err(|err| {
                    AcddError::new(
                        ErrorCode::SpecSchemaInvalid,
                        format!("failed to serialize ephemeral spec owners: {err}"),
                    )
                })?,
            );
        }
    }
    let fm_yaml = serde_yaml::to_string(&fm_val).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("failed to serialize ephemeral spec frontmatter: {err}"),
        )
    })?;

    let rendered = if include_goal_task {
        let effective_tags = if tags.is_empty() {
            default_task_tags()
        } else {
            tags.to_vec()
        };
        let task_ref = TaskRef::new("goal")?;
        let task_spec = TaskSpec {
            task_ref: task_ref.clone(),
            target: Some(trimmed_goal.to_owned()),
            spec: Some(trimmed_goal.to_owned()),
            scope: scope.to_vec(),
            extended_scope: Vec::new(),
            depends_on: Vec::new(),
            tags: effective_tags,
            invariants: Vec::new(),
            acceptance_criteria: Vec::new(),
            contract_revision: 1,
            status: SpecStatus::Planned,
            subtasks: Vec::new(),
            receipt: None,
        };
        let task_yaml_str = serialize_task_spec_yaml(&task_spec, false)?;

        format!(
            "---\n{}---\n\n# {}\n\n{}\n\n### task: {}\n\n```yaml\n{}```\n",
            fm_yaml, title, trimmed_goal, task_ref, task_yaml_str
        )
    } else {
        format!("---\n{}---\n\n# {}\n\n{}\n", fm_yaml, title, trimmed_goal)
    };
    parse_spec(&rendered)?;
    Ok(rendered)
}

fn serialize_task_spec_yaml(task: &TaskSpec, use_ref_key: bool) -> Result<String, AcddError> {
    let mut val = serde_yaml::to_value(task).map_err(yaml_ser_err)?;
    if use_ref_key {
        if let serde_yaml::Value::Mapping(ref mut map) = val {
            if let Some(v) = map.remove(serde_yaml::Value::String("task_ref".to_owned())) {
                map.insert(serde_yaml::Value::String("ref".to_owned()), v);
            }
        }
    }
    serde_yaml::to_string(&val).map_err(yaml_ser_err)
}

fn yaml_ser_err(err: serde_yaml::Error) -> AcddError {
    AcddError::new(
        ErrorCode::SpecSchemaInvalid,
        format!("failed to serialize spec YAML: {err}"),
    )
}

/// Deterministically render the final archive Markdown document against the active workspace `specs:`
/// registry and optional owning collection, updating `status`, `closure:`, and task entries.
pub fn render_archive_markdown_with_collections(
    original_raw: &str,
    input: &ArchiveRenderInput,
    owning_col: Option<(&str, &SpecConfig)>,
    collections: &BTreeMap<String, SpecConfig>,
) -> Result<(String, String), AcddError> {
    if input.closure.status != SpecStatus::Completed {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "archive closure.status must be 'completed'",
        ));
    }
    let parsed = parse_spec_with_collections(original_raw, owning_col, collections)?;
    let (fm_str, body) = split_frontmatter_required(original_raw)?;
    let mut fm_map = parse_yaml_mapping(fm_str, "spec frontmatter")?;
    fm_map.insert(
        serde_yaml::Value::String("status".to_owned()),
        serde_yaml::to_value(SpecStatus::Completed).map_err(yaml_ser_err)?,
    );
    fm_map.insert(
        serde_yaml::Value::String("closure".to_owned()),
        serde_yaml::to_value(&input.closure).map_err(yaml_ser_err)?,
    );
    let new_fm_yaml =
        serde_yaml::to_string(&serde_yaml::Value::Mapping(fm_map)).map_err(|err| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("failed to serialize archive frontmatter: {err}"),
            )
        })?;

    let task_token =
        crate::schema::resolve_spec_schema(parsed.spec.as_deref(), owning_col, collections) // allow-discard: fall back to default "task" item token
            .ok()
            .and_then(|s| s.items.get("tasks").and_then(|t| t.item.clone()))
            .unwrap_or_else(|| "task".to_owned());
    let blocks: Vec<LocatedItemBlock<'_>> = locate_item_blocks(body)?
        .into_iter()
        .filter(|b| b.item_token == task_token)
        .collect();
    let mut new_body = String::with_capacity(body.len() + 1024);
    let mut cursor = 0usize;

    for (task_idx, block) in blocks.iter().enumerate() {
        let existing = &parsed.tasks[task_idx];
        let mut updated = existing.clone();
        if let Some(patch) = input.tasks.get(&existing.task_ref) {
            for sub in &patch.subtasks {
                sub.validate(&existing.task_ref)?;
            }
            updated.status = patch.status;
            updated.extended_scope = patch.extended_scope.clone();
            updated.subtasks = patch.subtasks.clone();
            updated.receipt = patch.receipt.clone();
        }
        let orig_map = parse_yaml_mapping(
            block.yaml_slice,
            &format!("'### task: {}'", existing.task_ref),
        )?;
        let use_ref_key = orig_map.contains_key(serde_yaml::Value::String("ref".to_owned()))
            && !orig_map.contains_key(serde_yaml::Value::String("task_ref".to_owned()));
        let serialized_task = serialize_task_spec_yaml(&updated, use_ref_key)?;

        new_body.push_str(&body[cursor..block.yaml_byte_start]);
        new_body.push_str(&serialized_task);
        if !serialized_task.ends_with('\n') {
            new_body.push('\n');
        }
        cursor = block.yaml_byte_end;
    }
    new_body.push_str(&body[cursor..]);

    let body_trimmed = new_body.trim_start_matches('\n');
    let rendered = format!("---\n{new_fm_yaml}---\n\n{body_trimmed}");
    parse_spec_with_collections(&rendered, owning_col, collections)?;
    let digest = acdd_core::format::hash::sha256_hex(rendered.as_bytes());
    Ok((rendered, digest))
}

/// Extract numeric suffix from a specification ID matching `<PREFIX>-<NNN>...` (case-sensitive prefix).
pub fn extract_spec_number(spec_id: &str, prefix: &str) -> Option<u32> {
    let rest = spec_id.strip_prefix(prefix)?.strip_prefix('-')?;
    let digits_end = rest
        .bytes()
        .position(|b| !b.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits_end == 0 {
        return None;
    }
    rest[..digits_end].parse::<u32>().ok()
}

/// Format the next unique `<PREFIX>-<NNN>` identifier given the highest observed number.
pub fn format_next_spec_id(prefix: &str, digits: usize, max_existing: Option<u32>) -> String {
    let next = max_existing.unwrap_or(0).saturating_add(1);
    format!("{prefix}-{next:0digits$}")
}
