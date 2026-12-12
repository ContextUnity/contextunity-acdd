//! `swarm.over` coalescing and topological shard sorting.

use crate::workflow::when::resolve_json_path;
use acdd_core::contracts::swarm::{NamespaceRoot, WithSource};
use acdd_core::errors::{AcddError, ErrorCode};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Resolved item produced by `swarm.over` coalescing.
#[derive(Debug, Clone)]
pub(crate) struct SwarmShardItem {
    /// Deterministic shard identifier.
    pub id: String,
    /// Raw item JSON exposed as `item.*`.
    pub item: Value,
    /// Optional shared `swarm.over.args` payload.
    pub args: Option<Value>,
    /// Intra-swarm dependency shard IDs.
    pub depends_on: Vec<String>,
    /// Optional admitted scope globs for this shard.
    pub scope: Vec<String>,
    /// Optional tags for this shard.
    pub tags: Vec<String>,
}

/// Resolved collection produced by `swarm.over` coalescing.
#[derive(Debug, Clone, Default)]
pub(crate) struct ResolvedSwarmCollection {
    /// Resolved shard items from the first non-empty branch.
    pub items: Vec<SwarmShardItem>,
    /// True when the winning branch was `spec.tasks`.
    pub from_spec_tasks: bool,
}

fn resolve_expr_list(
    exprs: &[&str],
    spec_json: Option<&Value>,
    input_json: Option<&Value>,
    gate_outputs: &BTreeMap<String, Value>,
) -> Result<ResolvedSwarmCollection, AcddError> {
    for expr in exprs {
        for (root, path) in WithSource::parse_coalesce_branches(expr)? {
            let items = resolve_branch(&root, &path, spec_json, input_json, gate_outputs, None)?;
            if !items.is_empty() {
                let from_spec_tasks =
                    root == NamespaceRoot::Spec && path.len() == 1 && path[0] == "tasks";
                return Ok(ResolvedSwarmCollection {
                    items,
                    from_spec_tasks,
                });
            }
        }
    }
    Ok(ResolvedSwarmCollection::default())
}

/// Evaluate `swarm.over` left-to-right across `spec.*`, `input.*`, and `<gate_id>.*`.
pub(crate) fn resolve_swarm_over_with_origin(
    over: &WithSource,
    spec_json: Option<&Value>,
    input_json: Option<&Value>,
    gate_outputs: &BTreeMap<String, Value>,
) -> Result<ResolvedSwarmCollection, AcddError> {
    match over {
        WithSource::Expr(expr) => {
            resolve_expr_list(&[expr.as_str()], spec_json, input_json, gate_outputs)
        }
        WithSource::List(list) => {
            let refs: Vec<&str> = list.iter().map(String::as_str).collect();
            resolve_expr_list(&refs, spec_json, input_json, gate_outputs)
        }
        WithSource::Count { count } => Ok(ResolvedSwarmCollection {
            items: (0..*count)
                .map(|idx| {
                    let id = idx.to_string();
                    SwarmShardItem {
                        id: id.clone(),
                        item: json!({ "index": idx, "id": id }),
                        args: None,
                        depends_on: Vec::new(),
                        scope: Vec::new(),
                        tags: Vec::new(),
                    }
                })
                .collect(),
            from_spec_tasks: false,
        }),
        WithSource::Items { items, args } => Ok(ResolvedSwarmCollection {
            items: items
                .iter()
                .enumerate()
                .map(|(idx, val)| value_to_shard_item(None, val, idx, args.clone()))
                .collect::<Result<Vec<_>, _>>()?,
            from_spec_tasks: false,
        }),
    }
}

fn resolve_branch(
    root: &NamespaceRoot,
    path: &[String],
    spec_json: Option<&Value>,
    input_json: Option<&Value>,
    gate_outputs: &BTreeMap<String, Value>,
    args: Option<Value>,
) -> Result<Vec<SwarmShardItem>, AcddError> {
    let base = match root {
        NamespaceRoot::Spec => spec_json,
        NamespaceRoot::Input => input_json,
        NamespaceRoot::Gate(id) => gate_outputs.get(id),
        other => {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("unsupported swarm.over namespace root '{other:?}'"),
            ));
        }
    };
    let Some(target) = resolve_json_path(base, path) else {
        return Ok(Vec::new());
    };
    match target {
        Value::Array(arr) => arr
            .iter()
            .enumerate()
            .map(|(idx, val)| value_to_shard_item(None, val, idx, args.clone()))
            .collect(),
        Value::Object(map) => map
            .iter()
            .enumerate()
            .map(|(idx, (k, val))| value_to_shard_item(Some(k), val, idx, args.clone()))
            .collect(),
        Value::Null => Ok(Vec::new()),
        other => Ok(vec![value_to_shard_item(None, other, 0, args)?]),
    }
}

fn value_to_shard_item(
    key_hint: Option<&str>,
    val: &Value,
    idx: usize,
    args: Option<Value>,
) -> Result<SwarmShardItem, AcddError> {
    let id = key_hint
        .map(str::to_owned)
        .or_else(|| {
            val.get("id")
                .or_else(|| val.get("task_ref"))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| idx.to_string());
    if id.is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("swarm.over item at index {idx} resolved to an empty shard id"),
        ));
    }
    let depends_on = extract_string_list(val.get("depends_on"));
    let scope = extract_string_list(val.get("scope"));
    let tags = extract_string_list(val.get("tags"));
    Ok(SwarmShardItem {
        id,
        item: val.clone(),
        args,
        depends_on,
        scope,
        tags,
    })
}

fn extract_string_list(val: Option<&Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Topologically sort shard items by `depends_on`, rejecting unknown refs and cycles.
pub(crate) fn topo_sort_shards(
    shards: Vec<SwarmShardItem>,
) -> Result<Vec<SwarmShardItem>, AcddError> {
    if shards.is_empty() {
        return Ok(shards);
    }
    let mut id_to_idx: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, shard) in shards.iter().enumerate() {
        if id_to_idx.insert(shard.id.clone(), idx).is_some() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("duplicate swarm shard id '{}'", shard.id),
            ));
        }
    }
    let mut in_degree = vec![0usize; shards.len()];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); shards.len()];
    for (idx, shard) in shards.iter().enumerate() {
        for dep in &shard.depends_on {
            let Some(&dep_idx) = id_to_idx.get(dep) else {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!(
                        "swarm shard '{}' depends_on unknown shard '{}'",
                        shard.id, dep
                    ),
                ));
            };
            if dep_idx == idx {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    format!("swarm shard '{}' depends_on itself", shard.id),
                ));
            }
            in_degree[idx] += 1;
            dependents[dep_idx].push(idx);
        }
    }
    let mut queue: std::collections::VecDeque<usize> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(idx, &deg)| (deg == 0).then_some(idx))
        .collect();
    let mut ordered_indices = Vec::with_capacity(shards.len());
    while let Some(u) = queue.pop_front() {
        ordered_indices.push(u);
        for &v in &dependents[u] {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    if ordered_indices.len() != shards.len() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "swarm shard depends_on contains a dependency cycle",
        ));
    }
    let mut opt_shards: Vec<Option<SwarmShardItem>> = shards.into_iter().map(Some).collect();
    Ok(ordered_indices
        .into_iter()
        .filter_map(|idx| opt_shards[idx].take())
        .collect())
}
