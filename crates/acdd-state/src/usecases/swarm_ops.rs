//! Operational `acdd swarm` (`pulse`, `wait`, `select_next_in_container`) and peer blackboard
//! (`@mention` routing, `@coordinator` resolution, `thread_id`, `wait`) use-case handlers.

use crate::store::traits::StateReader;
use crate::types::{BlackboardListReq, NodeKind, NodeStatus, RunGraphSnapshot};
use crate::usecases::config::StateEngineConfig;
use crate::usecases::dto::{
    BlackboardReadReq, BlackboardReadResp, BlackboardWaitQueryReq, BlackboardWaitResp,
    SwarmPulseReq, SwarmWaitReq,
};
use crate::usecases::lifecycle::{
    parse_cursor_for_snapshot, parse_profile_from_run, resolve_run_optional,
};
use crate::usecases::queries::find_profile_gate_def_for_node_ref;
use crate::workflow::ResolvedWorkflow;
use acdd_core::contracts::ids::NodeCursor;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::CompositeDomainProvider;

pub(crate) fn normalize_cursor_opt(
    graph_opt: Option<&RunGraphSnapshot>,
    raw: &str,
) -> Result<String, AcddError> {
    if let Some(g) = graph_opt {
        parse_cursor_for_snapshot(g, raw)?
            .to_node_id()
            .map_err(AcddError::from)
    } else {
        raw.parse::<NodeCursor>()
            .map_err(AcddError::from)?
            .to_node_id()
            .map_err(AcddError::from)
    }
}

pub(crate) fn resolve_nearest_coordinator_and_thread(
    snapshot: &RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    start_node_id: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    let mut cur = start_node_id;
    let mut nearest_container: Option<&str> = None;
    let mut nearest_coord: Option<(&str, &str)> = None;
    while let Some(nid) = cur {
        let Some(node) = snapshot.nodes.iter().find(|n| n.node_id.as_str() == nid) else {
            break;
        };
        if node.kind == NodeKind::Container {
            if nearest_container.is_none() {
                nearest_container = Some(node.node_id.as_str());
            }
            if let Some(def) = find_profile_gate_def_for_node_ref(snapshot, profile, node) {
                if let Some(ref coord) = def.coordinator {
                    nearest_coord = Some((node.node_id.as_str(), coord.as_str()));
                    break;
                }
            }
        }
        cur = node.parent_id.as_ref().map(|p| p.as_str());
    }
    let thread_id = nearest_coord
        .map(|(cid, _)| cid.to_owned())
        .or_else(|| nearest_container.map(str::to_owned));
    let coord_container = nearest_coord.map(|(cid, _)| cid.to_owned());
    let coord_agent = nearest_coord.map(|(_, agent)| agent.to_owned());
    (coord_agent, coord_container, thread_id)
}

pub(crate) use crate::machine::swarm::scoped_coordinator_mention;

fn mention_tokens(payload: &str) -> Vec<&str> {
    let is_token_byte =
        |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':' | b'.' | b'[' | b']');
    let bytes = payload.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let prev_blocks = i > 0 && (is_token_byte(bytes[i - 1]) || bytes[i - 1] == b'@');
        if bytes[i] != b'@' || prev_blocks {
            i += 1;
            continue;
        }
        let start = i + 1;
        let end = bytes[start..]
            .iter()
            .position(|&b| !is_token_byte(b))
            .map_or(bytes.len(), |len| start + len);
        let token = payload[start..end].trim_end_matches(['.', ':']);
        if !token.is_empty() {
            tokens.push(token);
        }
        i = end;
    }
    tokens
}

pub(crate) fn extract_blackboard_mentions(
    snapshot: &RunGraphSnapshot,
    profile: &ResolvedWorkflow,
    node_id: Option<&str>,
    recipient_node_id: Option<&str>,
    payload: &str,
) -> (Vec<String>, Option<String>) {
    let (coord_agent, coord_container, thread_id) =
        resolve_nearest_coordinator_and_thread(snapshot, profile, node_id);
    let mut mentions = Vec::new();
    let mut push_unique = |val: String| {
        if !mentions.contains(&val) {
            mentions.push(val);
        }
    };

    for raw_tok in mention_tokens(payload) {
        let Ok(rec) = raw_tok.parse::<acdd_core::BlackboardRecipient>() else {
            continue;
        };
        let resolved = match rec {
            acdd_core::BlackboardRecipient::Coordinator => {
                match (coord_agent.as_deref(), coord_container.as_deref()) {
                    (Some(agent), Some(cid)) => scoped_coordinator_mention(agent, cid),
                    _ => "@coordinator".to_owned(),
                }
            }
            acdd_core::BlackboardRecipient::Node(cursor) => {
                parse_cursor_for_snapshot(snapshot, &cursor) // allow-discard: unparseable mention stays literal
                    .ok()
                    .and_then(|c| c.to_node_id().ok()) // allow-discard: invalid node id stays literal
                    .map_or_else(|| format!("@{cursor}"), |nid| format!("@{nid}"))
            }
            other => other.to_string(),
        };
        push_unique(resolved);
    }

    if let Some(rid) = recipient_node_id {
        push_unique(format!("@{rid}"));
    }
    (mentions, thread_id)
}

fn resolve_recipient_filter(
    graph_opt: Option<&RunGraphSnapshot>,
    context_node_id: Option<&str>,
    raw: &str,
) -> Result<String, AcddError> {
    let rec: acdd_core::BlackboardRecipient = raw.parse()?;
    match rec {
        acdd_core::BlackboardRecipient::Coordinator => {
            let Some(ctx_nid) = context_node_id else {
                return Err(AcddError::new(
                    ErrorCode::WorkflowSchemaInvalid,
                    "@coordinator recipient filter requires --thread-id or --node container context",
                ));
            };
            if let Some(g) = graph_opt {
                let profile = parse_profile_from_run(&g.run)?;
                let (coord_agent, coord_container, _) =
                    resolve_nearest_coordinator_and_thread(g, &profile, Some(ctx_nid));
                if let (Some(agent), Some(cid)) = (coord_agent, coord_container) {
                    return Ok(scoped_coordinator_mention(&agent, &cid));
                }
            }
            Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("no enclosing GateDef.coordinator found for '{ctx_nid}'"),
            ))
        }
        acdd_core::BlackboardRecipient::Node(cursor) => {
            if let Some(g) = graph_opt {
                // allow-discard: fall back to literal mention
                if let Ok(c) = parse_cursor_for_snapshot(g, &cursor) {
                    // allow-discard: fall back to literal mention
                    if let Ok(nid) = c.to_node_id() {
                        return Ok(format!("@{nid}"));
                    }
                }
            }
            Ok(format!("@{cursor}"))
        }
        other => Ok(other.to_string()),
    }
}

fn resolve_blackboard_thread_id(
    graph_opt: Option<&RunGraphSnapshot>,
    raw: &str,
    require_exists: bool,
    run_id: &acdd_core::contracts::ids::RunId,
) -> Result<String, AcddError> {
    if let Some(g) = graph_opt {
        // allow-discard: fall through to cursor match
        if let Ok((cid, _)) = resolve_container_node_id(g, raw) {
            return Ok(cid);
        }
        // allow-discard: fall through to raw thread id
        if let Ok(nid) = normalize_cursor_opt(Some(g), raw) {
            if g.nodes.iter().any(|n| n.node_id.as_str() == nid) {
                return Ok(nid);
            }
        }
        if !require_exists {
            // allow-discard: optional normalization keeps raw id
            return Ok(normalize_cursor_opt(Some(g), raw).unwrap_or_else(|_| raw.to_owned()));
        }
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("blackboard wait thread_id '{raw}' does not exist in run '{run_id}'"),
        ));
    }
    if require_exists {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("blackboard wait thread_id '{raw}' does not exist in run '{run_id}'"),
        ));
    }
    Ok(normalize_cursor_opt(None, raw).unwrap_or_else(|_| raw.to_owned())) // allow-discard: optional normalization keeps raw id
}

pub(crate) fn handle_blackboard_read(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    req: BlackboardReadReq,
) -> Result<BlackboardReadResp, AcddError> {
    let run = resolve_run_optional(config, reader, req.run.as_deref(), None, false)?.ok_or_else(
        || {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "no run found for blackboard read",
            )
        },
    )?;

    let graph_opt = reader.load_run_graph(&run.run_id)?;
    let node_id = req
        .node
        .as_deref()
        .map(|raw| normalize_cursor_opt(graph_opt.as_ref(), raw))
        .transpose()?;
    let recipient_node_id = req
        .recipient_node
        .as_deref()
        .map(|raw| normalize_cursor_opt(graph_opt.as_ref(), raw))
        .transpose()?;
    let thread_id = req
        .thread_id
        .as_ref()
        .map(|raw| {
            resolve_blackboard_thread_id(graph_opt.as_ref(), raw.as_str(), false, &run.run_id)
        })
        .transpose()?
        .map(acdd_core::contracts::ids::ThreadId::new)
        .transpose()?;
    let recipient = req
        .recipient
        .as_deref()
        .map(|raw| {
            resolve_recipient_filter(
                graph_opt.as_ref(),
                node_id
                    .as_deref()
                    .or_else(|| thread_id.as_ref().map(|t| t.as_str())),
                raw,
            )
        })
        .transpose()?;

    let page = reader.list_blackboard(
        &run.run_id,
        &BlackboardListReq {
            node_id: node_id
                .map(acdd_core::contracts::ids::NodeId::new)
                .transpose()?,
            recipient_node_id: recipient_node_id
                .map(acdd_core::contracts::ids::NodeId::new)
                .transpose()?,
            topic: req.topic,
            status: req.status,
            limit: req.limit.unwrap_or(50).clamp(1, 100),
            offset: req.offset,
            generation: req.generation,
            thread_id,
            since_seq: req.since_seq,
            recipient,
            mentions_only: req.mentions_only,
        },
    )?;

    Ok(BlackboardReadResp {
        run_id: run.run_id,
        items: page.items,
        total: page.total,
        generation: page.generation,
        limit: page.limit,
        offset: page.offset,
    })
}

pub(crate) fn handle_blackboard_wait(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    req: BlackboardWaitQueryReq,
) -> Result<BlackboardWaitResp, AcddError> {
    if req.wait.timeout_seconds == 0 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "blackboard wait requires a positive --timeout / timeout_seconds (> 0)",
        ));
    }
    let run = resolve_run_optional(config, reader, req.run.as_deref(), None, false)?.ok_or_else(
        || {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "no run found for blackboard wait",
            )
        },
    )?;
    let graph_opt = reader.load_run_graph(&run.run_id)?;
    let thread_id = req
        .wait
        .thread_id
        .as_ref()
        .map(|raw| {
            resolve_blackboard_thread_id(graph_opt.as_ref(), raw.as_str(), true, &run.run_id)
        })
        .transpose()?
        .map(acdd_core::contracts::ids::ThreadId::new)
        .transpose()?;

    let recipient = req
        .wait
        .recipient
        .as_ref()
        .map(|r| {
            resolve_recipient_filter(
                graph_opt.as_ref(),
                thread_id.as_ref().map(|t| t.as_str()),
                &r.to_string(),
            )
        })
        .transpose()?;

    let list_req = BlackboardListReq {
        limit: 100,
        offset: 0,
        thread_id: thread_id.clone(),
        since_seq: Some(req.wait.since_seq),
        recipient: recipient.clone(),
        mentions_only: req.wait.mentions_only,
        ..BlackboardListReq::default()
    };

    let waiter = reader.subscribe_wait(crate::store::traits::WaitTarget::Blackboard {
        run_id: run.run_id.clone(),
        thread_id,
        recipient,
        mentions_only: req.wait.mentions_only,
    });
    let deadline =
        std::time::Instant::now() + std::time::Duration::from_secs(req.wait.timeout_seconds);
    loop {
        let page = reader.list_blackboard(&run.run_id, &list_req)?;
        if !page.items.is_empty() {
            let last_seq = page
                .items
                .iter()
                .map(|i| i.seq)
                .max()
                .unwrap_or(req.wait.since_seq);
            return Ok(BlackboardWaitResp {
                run_id: run.run_id,
                items: page.items,
                last_seq,
                timed_out: false,
            });
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            return Ok(BlackboardWaitResp {
                run_id: run.run_id,
                items: Vec::new(),
                last_seq: req.wait.since_seq,
                timed_out: true,
            });
        }
        waiter.wait(deadline - now);
    }
}

/// The subtree of one swarm container in a run graph.
pub(crate) struct ContainerScope<'a> {
    /// Node id of the container.
    node_id: acdd_core::contracts::ids::NodeId,
    /// Container selector as resolved for display.
    label: String,
    parents: std::collections::HashMap<&'a str, Option<&'a str>>,
}

impl<'a> ContainerScope<'a> {
    /// Resolves the container `raw` (cursor, node id, or container gate id) in `snapshot`.
    pub(crate) fn resolve(snapshot: &'a RunGraphSnapshot, raw: &str) -> Result<Self, AcddError> {
        let (node_id, label) = resolve_container_node_id(snapshot, raw)?;
        let parents = snapshot
            .nodes
            .iter()
            .map(|n| (n.node_id.as_str(), n.parent_id.as_ref().map(|p| p.as_str())))
            .collect();
        Ok(Self {
            node_id: acdd_core::contracts::ids::NodeId::new(node_id)?,
            label,
            parents,
        })
    }

    /// Whether `node_id` is the container or one of its descendants.
    pub(crate) fn contains(&self, node_id: &str) -> bool {
        let mut cur = Some(node_id);
        while let Some(id) = cur {
            if id == self.node_id.as_str() {
                return true;
            }
            cur = self.parents.get(id).copied().flatten();
        }
        false
    }
}

fn resolve_container_node_id(
    snapshot: &RunGraphSnapshot,
    raw: &str,
) -> Result<(String, String), AcddError> {
    // allow-discard: fall through to gate_id lookup
    if let Ok(cursor) = parse_cursor_for_snapshot(snapshot, raw) {
        let nid = cursor.to_node_id()?;
        if snapshot.nodes.iter().any(|n| n.node_id.as_str() == nid) {
            return Ok((nid, cursor.to_string()));
        }
    }
    let trimmed = raw.trim();
    if let Some(found) = snapshot.nodes.iter().find(|n| {
        n.node_id.as_str() == trimmed
            || n.node_id.as_str() == format!("{trimmed}#0")
            || (n.kind == NodeKind::Container && n.gate_id.as_str() == trimmed)
    }) {
        return Ok((found.node_id.as_str().to_owned(), trimmed.to_owned()));
    }
    Err(AcddError::new(
        ErrorCode::WorkflowSchemaInvalid,
        format!(
            "swarm container '{raw}' does not exist in run '{}'",
            snapshot.run.run_id
        ),
    ))
}

pub(crate) fn handle_swarm_pulse(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    req: SwarmPulseReq,
) -> Result<acdd_core::SwarmPulseResp, AcddError> {
    let run = resolve_run_optional(config, reader, req.run.as_deref(), None, false)?.ok_or_else(
        || {
            AcddError::new(
                ErrorCode::RunSelectorAmbiguous,
                "no run found for swarm pulse",
            )
        },
    )?;
    let snapshot = reader.load_run_graph(&run.run_id)?.ok_or_else(|| {
        AcddError::new(
            ErrorCode::RunSelectorAmbiguous,
            format!("run graph missing for '{}'", run.run_id),
        )
    })?;

    let container = req
        .container
        .as_deref()
        .map(|raw| ContainerScope::resolve(&snapshot, raw))
        .transpose()?;

    let mut active = 0usize;
    let mut ready = 0usize;
    let mut completed = 0usize;
    let mut failed = 0usize;
    let mut pending = 0usize;
    let mut unsettled_container = false;

    for node in &snapshot.nodes {
        if container
            .as_ref()
            .is_some_and(|c| !c.contains(node.node_id.as_str()))
        {
            continue;
        }
        if node.kind == NodeKind::Container {
            match node.status {
                NodeStatus::Pending
                | NodeStatus::Ready
                | NodeStatus::InProgress
                | NodeStatus::Stale => {
                    unsettled_container = true;
                }
                NodeStatus::Escalated => failed += 1,
                NodeStatus::Completed | NodeStatus::Cancelled => {}
            }
            continue;
        }
        match node.status {
            NodeStatus::InProgress => active += 1,
            NodeStatus::Ready => ready += 1,
            NodeStatus::Completed => completed += 1,
            NodeStatus::Escalated => failed += 1,
            NodeStatus::Pending | NodeStatus::Stale => pending += 1,
            NodeStatus::Cancelled => {}
        }
    }

    let settled = !unsettled_container && active == 0 && ready == 0 && pending == 0;
    let health = provider
        .swarm_health(
            run.run_id.as_str(),
            container.as_ref().map(|c| c.label.as_str()),
        )
        .map_err(|err| AcddError::new(ErrorCode::DomainCapabilityUnavailable, err.to_string()))?;

    Ok(acdd_core::SwarmPulseResp {
        run_id: run.run_id.clone(),
        container: container.map(|c| c.label),
        active,
        ready,
        completed,
        failed,
        settled,
        health,
    })
}

pub(crate) fn handle_swarm_wait(
    config: &StateEngineConfig,
    reader: &dyn StateReader,
    provider: &CompositeDomainProvider,
    req: SwarmWaitReq,
) -> Result<acdd_core::SwarmPulseResp, AcddError> {
    if req.timeout_seconds == 0 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "swarm wait requires a positive --timeout / timeout_seconds (> 0)",
        ));
    }
    let waiter = reader.subscribe_wait(crate::store::traits::WaitTarget::AnyStateChange);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(req.timeout_seconds);
    let pulse_req = SwarmPulseReq {
        run: req.run,
        container: req.container,
    };
    loop {
        let pulse = handle_swarm_pulse(config, reader, provider, pulse_req.clone())?;
        if pulse.settled {
            return Ok(pulse);
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            return Ok(pulse);
        }
        waiter.wait(deadline - now);
    }
}
