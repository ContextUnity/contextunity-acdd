use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::json;

use crate::ast::relations;
use crate::languages::context::LanguageContext;
use crate::languages::manifests::syntax::{AttributeRegistrationKind, SyntaxOperation};
use crate::languages::types::SyntaxContext;
use crate::models::{tags::LanguageId, tags::NodeKind, Edge, Facts, Node};
use crate::semantic::{ExtractionRuleOrigin, FrameworkFact, FrameworkScopeFacts, ValueFlowFacts};

pub(super) enum PendingKind {
    Route {
        method: String,
        path: String,
        handler: Option<String>,
    },
    Named {
        cat: AttributeRegistrationKind,
        explicit: Option<String>,
    },
}

pub(super) struct PendingReg {
    pub(super) rule_idx: usize,
    pub(super) row: usize,
    pub(super) col: usize,
    pub(super) kind: PendingKind,
}

pub(super) struct PreparedState {
    pub(super) rules: Arc<LanguageContext>,
    pub(super) signals: BTreeSet<String>,
    pub(super) pending: HashMap<usize, Vec<PendingReg>>,
}

thread_local! {
    pub(super) static STATE: RefCell<Option<PreparedState>> = const { RefCell::new(None) };
}
fn emit_pending(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    func_owner: Option<(String, String, bool)>,
) {
    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let Some(state) = borrow.as_mut() else { return };
        if !state.signals.is_empty() {
            facts
                .activation_signals
                .syntax_attributes
                .extend(std::mem::take(&mut state.signals));
        }
        let Some(list) = state.pending.get(&ctx.node.start_byte()) else { return };
        let Some(m) = facts.nodes.first() else { return };
        let (mod_id, mod_qual, path, mod_test) =
            (m.id.clone(), m.qualname.clone(), m.path.clone(), m.is_test);
        let is_test = func_owner
            .as_ref()
            .map_or_else(|| mod_test || super::super::has_cfg_test(ctx.node, ctx.source), |f| f.2);

        for reg in list {
            let rule = &state.rules.syntax_rules[reg.rule_idx];
            if !state.rules.is_syntax_rule_active(rule, &path, &facts.activation_signals) {
                continue;
            }
            let provider = match &rule.operation {
                SyntaxOperation::AttributeRegistration { provider, .. }
                | SyntaxOperation::RouteBuilderCall { provider, .. } => provider.as_str(),
                _ => continue,
            };
            let line = reg.row + ctx.offset + 1;
            let origin = ValueFlowFacts {
                framework: Some(Box::new(FrameworkScopeFacts {
                    facts: vec![FrameworkFact::RuleOrigin(ExtractionRuleOrigin {
                        pack: rule.pack.clone(),
                        rule: rule.id.clone(),
                    })],
                    ..Default::default()
                })),
                ..Default::default()
            };
            let (kind, id, name, qual, details, direct_dst, ref_expr, ev) = match &reg.kind {
                PendingKind::Route { method, path: rp, handler } => {
                    let h = handler
                        .as_deref()
                        .or_else(|| func_owner.as_ref().map(|f| f.0.as_str()));
                    let Some(h) = h else { continue };
                    let id = format!("route:{path}:{line}:{}:{method}", reg.col);
                    let name = format!("{method} {rp}");
                    let details = json!({
                        "method": method, "route_path": rp, "handler": h, "handlers": [h],
                        "framework": provider, "pack": rule.pack, "rule": rule.id, "value_flow": origin,
                    });
                    let direct = handler.is_none().then(|| h.to_owned());
                    let r = handler.as_deref();
                    (
                        NodeKind::Route,
                        id,
                        name.clone(),
                        format!("{mod_qual}.{name}"),
                        details,
                        direct,
                        r,
                        "configured route attribute",
                    )
                }
                PendingKind::Named { cat, explicit } => {
                    let Some((func_id, func_name, _)) = &func_owner else { continue };
                    let (kind, prefix, seg) = match cat {
                        AttributeRegistrationKind::Tool => {
                            (NodeKind::ToolRegistration, "tool-registration", "tool")
                        }
                        AttributeRegistrationKind::CliCommand => {
                            (NodeKind::CliCommandRegistration, "cli_command_registration", "cli")
                        }
                        _ => (
                            NodeKind::EventHandlerRegistration,
                            "event_handler_registration",
                            "event",
                        ),
                    };
                    let adv = explicit.as_deref().unwrap_or(func_name.as_str());
                    let id = crate::models::NodeId::new(prefix, &path, line, func_name).to_string();
                    let status = if explicit.is_some() { "explicit" } else { "default" };
                    let details = json!({
                        "framework": provider, "pack": rule.pack, "rule": rule.id,
                        "advertised_name": adv, "name_status": status, "handler": func_id,
                        "value_flow": origin,
                    });
                    (
                        kind,
                        id,
                        adv.to_owned(),
                        format!("{mod_qual}.{seg}.{adv}"),
                        details,
                        Some(func_id.clone()),
                        None,
                        "attributed function",
                    )
                }
            };
            if facts.nodes.iter().any(|n| n.id == id) {
                continue;
            }
            facts.pending_flow_nodes.push(facts.nodes.len());
            facts.nodes.push(Node {
                native_semantic: None,
                id: id.clone(),
                kind,
                name,
                qualname: qual,
                path: path.clone(),
                line,
                end_line: line,
                is_test,
                language: LanguageId::Rust,
                generated: false,
                details,
            });
            facts.edges.push(Edge {
                src: mod_id.clone(),
                dst: id.clone(),
                kind: "contains".into(),
                path: path.clone(),
                line,
                evidence: "configured rust registration".into(),
                confidence: "exact".into(),
            });
            if let Some(dst) = direct_dst {
                facts.edges.push(Edge {
                    src: id,
                    dst,
                    kind: "handles".into(),
                    path: path.clone(),
                    line,
                    evidence: ev.into(),
                    confidence: "exact".into(),
                });
            } else if let Some(expr) = ref_expr {
                relations::reference(facts, &id, expr, "handles", line);
            }
        }
    });
}

pub(in super::super) fn extract_attribute_registrations(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
) {
    let func = facts
        .nodes
        .iter()
        .rev()
        .find(|n| n.id == ctx.owner)
        .map(|f| (f.id.clone(), f.name.clone(), f.is_test));
    if func.is_some() {
        emit_pending(ctx, facts, func);
    }
}

pub(in super::super) fn extract_route_builder_calls(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
) {
    emit_pending(ctx, facts, None);
}
