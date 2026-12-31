use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use serde_json::json;

use crate::ast::relations;
use crate::languages::context::LanguageContext;
use crate::languages::manifests::syntax::{AttributeRegistrationKind, SyntaxOperation};
use crate::languages::types::SyntaxContext;
use crate::models::{tags::LanguageId, tags::NodeKind, Edge, Facts, Node};
use crate::semantic::types::{
    framework_facts::ExtractionRuleOrigin,
    model::{FrameworkFact, FrameworkScopeFacts, ValueFlowFacts},
};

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

impl PreparedState {
    /// Hands the activation signals collected so far over to the file's facts.
    fn publish_signals(&mut self, facts: &mut Facts) {
        if !self.signals.is_empty() {
            facts
                .activation_signals
                .record(std::mem::take(&mut self.signals));
        }
    }
}

thread_local! {
    pub(super) static STATE: RefCell<Option<PreparedState>> = const { RefCell::new(None) };
}
struct EmittedRegistration<'a> {
    kind: NodeKind,
    id: String,
    name: String,
    qual: String,
    details: serde_json::Value,
    direct_dst: Option<String>,
    ref_expr: Option<&'a str>,
    evidence: &'static str,
}

struct EmissionRuleMeta<'a> {
    provider: &'a str,
    pack: &'a str,
    rule_id: crate::models::RuleIdRef<'a>,
    path: &'a str,
    mod_qual: &'a str,
    line: usize,
}

fn build_emitted_registration<'a>(
    reg: &'a PendingReg,
    meta: &EmissionRuleMeta<'_>,
    func_owner: Option<&(String, String, bool)>,
) -> Option<EmittedRegistration<'a>> {
    let origin = ValueFlowFacts {
        framework: Some(Box::new(FrameworkScopeFacts {
            facts: vec![FrameworkFact::RuleOrigin(ExtractionRuleOrigin {
                pack: meta.pack.to_owned(),
                rule: meta.rule_id.as_str().to_owned(),
            })],
            ..Default::default()
        })),
        ..Default::default()
    };
    match &reg.kind {
        PendingKind::Route {
            method,
            path: rp,
            handler,
        } => {
            let h = handler
                .as_deref()
                .or_else(|| func_owner.map(|f| f.0.as_str()))?;
            let id = format!("route:{}:{}:{}:{method}", meta.path, meta.line, reg.col);
            let name = format!("{method} {rp}");
            let details = json!({
                "method": method, "route_path": rp, "handler": h, "handlers": [h],
                "framework": meta.provider, "pack": meta.pack, "rule": meta.rule_id, "value_flow": origin,
            });
            Some(EmittedRegistration {
                kind: NodeKind::Route,
                id,
                qual: format!("{}.{name}", meta.mod_qual),
                name,
                details,
                direct_dst: handler.is_none().then(|| h.to_owned()),
                ref_expr: handler.as_deref(),
                evidence: "configured route attribute",
            })
        }
        PendingKind::Named { cat, explicit } => {
            let (func_id, func_name, _) = func_owner?;
            let (kind, prefix, seg) = match cat {
                AttributeRegistrationKind::Tool => {
                    (NodeKind::ToolRegistration, "tool-registration", "tool")
                }
                AttributeRegistrationKind::CliCommand => (
                    NodeKind::CliCommandRegistration,
                    "cli_command_registration",
                    "cli",
                ),
                _ => (
                    NodeKind::EventHandlerRegistration,
                    "event_handler_registration",
                    "event",
                ),
            };
            let adv = explicit.as_deref().unwrap_or(func_name.as_str());
            let id =
                crate::models::NodeId::new(prefix, meta.path, meta.line, func_name).to_string();
            let status = if explicit.is_some() {
                "explicit"
            } else {
                "default"
            };
            let details = json!({
                "framework": meta.provider, "pack": meta.pack, "rule": meta.rule_id,
                "advertised_name": adv, "name_status": status, "handler": func_id,
                "value_flow": origin,
            });
            Some(EmittedRegistration {
                kind,
                id,
                name: adv.to_owned(),
                qual: format!("{}.{seg}.{adv}", meta.mod_qual),
                details,
                direct_dst: Some(func_id.clone()),
                ref_expr: None,
                evidence: "attributed function",
            })
        }
    }
}

fn emit_pending_from_state(
    state: &mut PreparedState,
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    func_owner: Option<(String, String, bool)>,
) {
    state.publish_signals(facts);
    let Some(list) = state.pending.get(&ctx.node.start_byte()) else {
        return;
    };
    let Some(m) = facts.nodes.first() else {
        return;
    };
    let (mod_id, mod_qual, path, mod_test) =
        (m.id.clone(), m.qualname.clone(), m.path.clone(), m.is_test);
    let is_test = func_owner.as_ref().map_or_else(
        || mod_test || super::super::has_cfg_test(ctx.node, ctx.source),
        |f| f.2,
    );

    for reg in list {
        let rule = &state.rules.syntax_rules[reg.rule_idx];
        if !state
            .rules
            .is_syntax_rule_active(rule, &path, &facts.activation_signals)
        {
            continue;
        }
        let provider = match &rule.operation {
            SyntaxOperation::AttributeRegistration { provider, .. }
            | SyntaxOperation::RouteBuilderCall { provider, .. } => provider.as_str(),
            _ => continue,
        };
        let line = reg.row + ctx.offset + 1;
        let meta = EmissionRuleMeta {
            provider,
            pack: &rule.pack,
            rule_id: crate::models::RuleIdRef(rule.id.as_str()),
            path: &path,
            mod_qual: &mod_qual,
            line,
        };
        let Some(emitted) = build_emitted_registration(reg, &meta, func_owner.as_ref()) else {
            continue;
        };
        if facts.nodes.iter().any(|n| n.id == emitted.id) {
            continue;
        }
        facts.push_deferred_node(Node {
            native_semantic: None,
            id: emitted.id.clone(),
            kind: emitted.kind,
            name: emitted.name,
            qualname: emitted.qual,
            path: path.clone(),
            line,
            end_line: line,
            is_test,
            language: LanguageId::Rust,
            generated: false,
            details: emitted.details,
        });
        facts.push_edge(Edge {
            src: mod_id.clone(),
            dst: emitted.id.clone(),
            kind: "contains".into(),
            path: path.clone(),
            line,
            evidence: "configured rust registration".into(),
            confidence: "exact".into(),
            in_loop: false,
        });
        if let Some(dst) = emitted.direct_dst {
            facts.push_edge(Edge {
                src: emitted.id,
                dst,
                kind: "handles".into(),
                path: path.clone(),
                line,
                evidence: emitted.evidence.into(),
                confidence: "exact".into(),
                in_loop: false,
            });
        } else if let Some(expr) = emitted.ref_expr {
            relations::reference(facts, &emitted.id, expr, "handles", line);
        }
    }
}

fn emit_pending(
    ctx: &SyntaxContext<'_, '_>,
    facts: &mut Facts,
    func_owner: Option<(String, String, bool)>,
) {
    STATE.with(|cell| {
        let mut borrow = cell.borrow_mut();
        if let Some(state) = borrow.as_mut() {
            emit_pending_from_state(state, ctx, facts, func_owner);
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
