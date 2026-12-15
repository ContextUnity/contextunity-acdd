//! Version-2 `WorkflowDef` schema definitions, patch types, and strict `deny_unknown_fields` deserialization.

mod agents;
mod commands_proofs;
mod common;
mod gates;
mod save;

pub use agents::*;
pub use commands_proofs::*;
pub use common::*;
pub use gates::*;
pub use save::*;

use super::limits::{ResourceLimits, ResourceLimitsPatch};
use crate::types::SaveAction;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::format::canonical_json_string;
use acdd_core::subsystems::SubsystemRegistry;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Strictly parsed single version-2 profile YAML document (`#[serde(deny_unknown_fields)]`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowDef {
    /// Schema version (must equal `2`).
    pub version: u32,
    /// Optional inheritance source (`base | code | audit | none | <path>[:<sha256_prefix>]`).
    #[serde(default)]
    pub inherit: Option<String>,
    /// Field-wise Git policy overrides.
    #[serde(default)]
    pub git: Option<GitPolicyPatch>,
    /// Top-level default save action for terminal root gate (`none | commit`).
    #[serde(default)]
    pub save: PatchField<SaveAction>,
    /// Goal-run scope derivation capability (`explicit` | `spec_planning`).
    #[serde(default)]
    pub goal_scope: Option<GoalScopePolicy>,
    /// Allowed task tags (`"default"` is always implicitly permitted).
    #[serde(default)]
    pub tags: PatchField<BTreeSet<String>>,
    /// Declarative project-protected path globs.
    #[serde(default)]
    pub protected_paths: PatchField<Vec<String>>,
    /// Default MCP tool allowlist inherited by gates omitting `tools:`.
    #[serde(default)]
    pub default_tools: PatchField<Vec<String>>,
    /// Key-wise agent definitions (`null` deletes an inherited agent).
    #[serde(default)]
    pub agents: BTreeMap<String, Option<AgentPatch>>,
    /// Key-wise command slot definitions (`null` deletes an inherited command).
    #[serde(default)]
    pub commands: BTreeMap<String, Option<CommandDef>>,
    /// Key-wise path-pattern command argument mappings (`null` deletes a key).
    #[serde(default)]
    pub scope_args_by_pattern: BTreeMap<String, Option<String>>,
    /// Key-wise named proof schema catalog (`null` deletes an entry).
    #[serde(default)]
    pub proofs: BTreeMap<String, Option<ProofCatalogDef>>,
    /// Key-wise guidance slot catalog (`null` deletes a slot).
    #[serde(default)]
    pub guidance: BTreeMap<String, Option<GuidanceEntry>>,
    /// Key-wise named documentation path globs (`null` deletes an inherited path entry).
    #[serde(default)]
    pub paths: BTreeMap<String, Option<Vec<String>>>,
    /// Key-wise review contour catalog (`null` deletes a contour).
    #[serde(default)]
    pub contours: BTreeMap<String, Option<ContourDef>>,
    /// Key-wise reusable gate templates (`null` deletes a template).
    #[serde(default)]
    pub gate_templates: BTreeMap<String, Option<GateTemplate>>,
    /// Subsystem/domain enablement overrides.
    #[serde(default)]
    pub modules: Option<SubsystemRegistryPatch>,
    /// Field-wise resource limit overrides.
    #[serde(default)]
    pub limits: Option<ResourceLimitsPatch>,
    /// Ordered root gates and `swarm:` containers replacing inherited gates.
    #[serde(default)]
    pub gates: Option<Vec<RawGateItem>>,
    /// Targeted patch entries modifying inherited gates by ID, cursor, `after:`/`before:`, or `<id>: null`.
    #[serde(default)]
    pub gates_patch: Option<Vec<RawGateItem>>,
}

/// Fully resolved, inherited, and template-expanded `WorkflowDef` persisted in `runs.profile_json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResolvedWorkflow {
    /// Workflow schema version (`2`).
    pub version: u32,
    /// Resolved workflow identifier (e.g. `"base"`, `"code"`, `"documentation"`, or workspace relative path).
    #[serde(alias = "profile_id")]
    pub workflow_id: String,
    /// Resolved Git isolation/worktree policy.
    pub git: GitPolicy,
    /// Default terminal root-gate persistence action.
    pub save: SaveAction,
    /// Declared goal-run scope derivation capability.
    #[serde(skip_serializing_if = "GoalScopePolicy::is_explicit")]
    pub goal_scope: GoalScopePolicy,
    /// Admitted tags (`"default"` is always included).
    pub tags: BTreeSet<String>,
    /// Protected path globs forbidding agent writes.
    pub protected_paths: Vec<String>,
    /// Default tool allowlist inherited by gates that omit `tools:`.
    pub default_tools: Vec<String>,
    /// Resolved agent definitions.
    pub agents: BTreeMap<String, AgentDef>,
    /// Resolved command slots.
    pub commands: BTreeMap<String, CommandDef>,
    /// Workflow-level path-pattern scope arguments.
    pub scope_args_by_pattern: BTreeMap<String, String>,
    /// Resolved proof schema catalog.
    pub proofs: BTreeMap<String, ProofCatalogDef>,
    /// Resolved guidance slot catalog.
    pub guidance: BTreeMap<String, GuidanceEntry>,
    /// Resolved named documentation path globs (`paths.<name>`).
    #[serde(default)]
    pub paths: BTreeMap<String, Vec<String>>,
    /// Resolved review contour catalog.
    pub contours: BTreeMap<String, ContourDef>,
    /// Resolved gate templates (already expanded into `gates`).
    pub gate_templates: BTreeMap<String, GateTemplate>,
    /// Resolved subsystem/domain enablement registry.
    pub modules: SubsystemRegistry,
    /// Resolved resource and timeout limits.
    pub limits: ResourceLimits,
    /// Resolved ordered workflow gate graph.
    pub gates: Vec<GateDef>,
}

impl Default for ResolvedWorkflow {
    fn default() -> Self {
        Self {
            version: 2,
            workflow_id: "code".to_owned(),
            git: GitPolicy::default(),
            save: SaveAction::Commit,
            goal_scope: GoalScopePolicy::Explicit,
            tags: BTreeSet::from(["default".to_owned()]),
            protected_paths: Vec::new(),
            default_tools: Vec::new(),
            agents: BTreeMap::new(),
            commands: BTreeMap::new(),
            scope_args_by_pattern: BTreeMap::new(),
            proofs: BTreeMap::new(),
            guidance: BTreeMap::new(),
            paths: BTreeMap::new(),
            contours: BTreeMap::new(),
            gate_templates: BTreeMap::new(),
            modules: SubsystemRegistry::default(),
            limits: ResourceLimits::default(),
            gates: Vec::new(),
        }
    }
}

/// How `acdd start --goal` without `--scope` derives the run scope (declared workflow capability).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalScopePolicy {
    /// Only an explicit `--scope` admits paths.
    #[default]
    Explicit,
    /// Derive documentation, spec, and workflow roots for spec planning.
    SpecPlanning,
}

impl GoalScopePolicy {
    fn is_explicit(&self) -> bool {
        *self == Self::Explicit
    }
}

/// Key-wise merge where an explicit `null` deletes the inherited entry.
fn merge_keyed<V>(target: &mut BTreeMap<String, V>, patch: BTreeMap<String, Option<V>>) {
    for (key, value) in patch {
        match value {
            None => target.remove(&key),
            Some(v) => target.insert(key, v),
        };
    }
}

impl ResolvedWorkflow {
    /// Applies every non-gate field of one inheritance layer, handing back the layer's `gates` and
    /// `gates_patch` for the resolver that owns the gate tree.
    pub(crate) fn apply_layer(
        &mut self,
        parsed: WorkflowDef,
    ) -> (Option<Vec<RawGateItem>>, Option<Vec<RawGateItem>>) {
        if let Some(git_patch) = parsed.git {
            self.git.merge(git_patch);
        }
        parsed.save.apply(&mut self.save, || SaveAction::Commit);
        if let Some(goal_scope) = parsed.goal_scope {
            self.goal_scope = goal_scope;
        }
        match parsed.tags {
            PatchField::Unset => {}
            PatchField::Clear => self.tags.clear(),
            PatchField::Set(tags) => self.tags = tags,
        }
        self.tags.insert("default".to_owned());
        parsed
            .protected_paths
            .apply(&mut self.protected_paths, Vec::new);
        parsed
            .default_tools
            .apply(&mut self.default_tools, Vec::new);
        for (name, patch_opt) in parsed.agents {
            if let Some(patch) = patch_opt {
                self.agents.entry(name).or_default().merge(patch);
            } else {
                self.agents.remove(&name);
            }
        }
        merge_keyed(&mut self.commands, parsed.commands);
        merge_keyed(
            &mut self.scope_args_by_pattern,
            parsed.scope_args_by_pattern,
        );
        merge_keyed(&mut self.proofs, parsed.proofs);
        merge_keyed(&mut self.guidance, parsed.guidance);
        merge_keyed(&mut self.paths, parsed.paths);
        merge_keyed(&mut self.contours, parsed.contours);
        merge_keyed(&mut self.gate_templates, parsed.gate_templates);
        if let Some(mod_patch) = parsed.modules {
            self.modules = mod_patch.apply(std::mem::take(&mut self.modules));
        }
        if let Some(lim_patch) = parsed.limits {
            self.limits.apply(lim_patch);
        }
        (parsed.gates, parsed.gates_patch)
    }

    /// Neutralizes `save: commit` workflow-wide for `in_place` isolation.
    pub fn neutralize_in_place_save(&mut self) {
        self.save = SaveAction::None;
        for gate in &mut self.gates {
            gate.neutralize_commit();
        }
    }

    /// Return the effective tool allowlist for `gate`, falling back to `self.default_tools` when `gate.tools` is `None`.
    pub fn effective_tools<'a>(&'a self, gate: &'a GateDef) -> &'a [String] {
        gate.tools.as_deref().unwrap_or(&self.default_tools)
    }

    /// Project coordinator-facing dispatch metadata for `gate` at `cursor`.
    pub fn gate_dispatch_info(
        &self,
        cursor: impl Into<String>,
        gate: &GateDef,
        include_guidance: bool,
    ) -> GateDispatchInfo {
        let agent_def = gate.agent.as_deref().and_then(|name| self.agents.get(name));
        GateDispatchInfo {
            cursor: cursor.into(),
            agent: gate.agent.clone(),
            mode: agent_def.map(|r| r.mode),
            reuse: agent_def.map(|r| r.reuse.clone()),
            models: agent_def.map(|r| r.models.clone()).unwrap_or_default(),
            guidance: if include_guidance {
                agent_def.and_then(|r| r.guidance.clone())
            } else {
                None
            },
            command: gate.command.clone(),
            call: gate.call.clone(),
        }
    }

    /// Build the ordered compact coordinator dispatch plan across all executable gates in this workflow.
    pub fn dispatch_plan(&self) -> Vec<GateDispatchInfo> {
        let mut out = Vec::new();
        self.collect_dispatch_plan(&self.gates, None, &mut out);
        out
    }

    fn collect_dispatch_plan(
        &self,
        gates: &[GateDef],
        prefix: Option<&str>,
        out: &mut Vec<GateDispatchInfo>,
    ) {
        for gate in gates {
            let cursor = match prefix {
                Some(p) => format!("{p}.{}", gate.id),
                None => gate.id.clone(),
            };
            if let Some(ref swarm) = gate.swarm {
                if swarm.gates.is_empty() {
                    out.push(self.gate_dispatch_info(cursor, gate, false));
                } else {
                    self.collect_dispatch_plan(&swarm.gates, Some(&cursor), out);
                }
                continue;
            }
            if gate.gates.is_empty() {
                out.push(self.gate_dispatch_info(cursor, gate, false));
            } else {
                self.collect_dispatch_plan(&gate.gates, Some(&cursor), out);
            }
        }
    }

    /// Serialize this resolved workflow into canonical JSON for storage in `runs.profile_json`.
    pub fn to_canonical_json(&self) -> Result<String, AcddError> {
        let value = serde_json::to_value(self).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize ResolvedWorkflow: {err}"),
            )
        })?;
        Ok(canonical_json_string(&value))
    }

    /// Deserialize a persisted `ResolvedWorkflow` snapshot (`runs.profile_json`),
    /// normalizing pre-AC-005 legacy keys (`roles`, `gate.role`, `gate.receipt`, `gate.tasks`)
    /// so existing runs in migrated SQLite databases remain readable.
    pub fn from_persisted_json(raw: &str) -> Result<Self, serde_json::Error> {
        match serde_json::from_str::<Self>(raw) {
            Ok(profile) => Ok(profile),
            Err(first_err) => {
                let Ok(mut value) = serde_json::from_str::<serde_json::Value>(raw) else {
                    return Err(first_err);
                };
                if !normalize_legacy_persisted_workflow(&mut value) {
                    return Err(first_err);
                }
                serde_json::from_value::<Self>(value)
            }
        }
    }
}

fn normalize_legacy_persisted_workflow(value: &mut serde_json::Value) -> bool {
    let Some(obj) = value.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    if let Some(mut roles) = obj.remove("roles") {
        if let Some(roles_map) = roles.as_object_mut() {
            for role in roles_map.values_mut() {
                if let Some(role_obj) = role.as_object_mut() {
                    if let Some(reuse_on_reject) = role_obj.remove("reuse_on_reject") {
                        if !role_obj.contains_key("reuse") {
                            let policy = if reuse_on_reject.as_bool() == Some(true) {
                                "on_reject"
                            } else {
                                "never"
                            };
                            role_obj.insert(
                                "reuse".to_owned(),
                                serde_json::Value::String(policy.to_owned()),
                            );
                        }
                    }
                }
            }
        }
        let agents_empty = obj
            .get("agents")
            .and_then(serde_json::Value::as_object)
            .is_none_or(serde_json::Map::is_empty);
        if agents_empty {
            obj.insert("agents".to_owned(), roles);
        }
        changed = true;
    }
    if let Some(gates) = obj
        .get_mut("gates")
        .and_then(serde_json::Value::as_array_mut)
    {
        for gate in gates {
            changed |= normalize_legacy_gate_value(gate);
        }
    }
    changed
}

fn build_save_options(
    variant: &str,
    immutable: bool,
    report: Option<serde_json::Value>,
) -> serde_json::Value {
    let mut opts = serde_json::Map::new();
    opts.insert("immutable".to_owned(), serde_json::Value::Bool(immutable));
    if let Some(r) = report {
        opts.insert("report".to_owned(), r);
    }
    let mut outer = serde_json::Map::new();
    outer.insert(variant.to_owned(), serde_json::Value::Object(opts));
    serde_json::Value::Object(outer)
}

fn normalize_legacy_save_policy(save: &mut serde_json::Value) -> bool {
    const LEGACY_KEYS: &[&str] = &["post", "archive", "prune", "immutable", "report"];
    let Some(obj) = save.as_object() else {
        return false;
    };
    if !obj.keys().any(|k| LEGACY_KEYS.contains(&k.as_str()))
        || obj.keys().any(|k| !LEGACY_KEYS.contains(&k.as_str()))
    {
        return false;
    }
    let post = match obj.get("post") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s))
            if matches!(
                s.as_str(),
                "none" | "readonly" | "snapshot" | "commit" | "handoff"
            ) =>
        {
            Some(s.as_str())
        }
        _ => return false,
    };
    let parse_bool = |key: &str| match obj.get(key) {
        None | Some(serde_json::Value::Null) => Some(false),
        Some(serde_json::Value::Bool(b)) => Some(*b),
        _ => None,
    };
    let Some(immutable) = parse_bool("immutable") else {
        return false;
    };
    let Some(archive) = parse_bool("archive") else {
        return false;
    };
    let Some(prune) = parse_bool("prune") else {
        return false;
    };
    let report = obj.get("report").cloned().filter(|v| !v.is_null());

    if archive || prune || post == Some("handoff") {
        let mut handoff = serde_json::Map::new();
        handoff.insert("immutable".to_owned(), serde_json::Value::Bool(immutable));
        handoff.insert("archive".to_owned(), serde_json::Value::Bool(archive));
        handoff.insert("prune".to_owned(), serde_json::Value::Bool(prune));
        if let Some(r) = report {
            handoff.insert("report".to_owned(), r);
        }
        let mut outer = serde_json::Map::new();
        outer.insert("handoff".to_owned(), serde_json::Value::Object(handoff));
        *save = serde_json::Value::Object(outer);
    } else if post == Some("commit") {
        *save = build_save_options("commit", immutable, report);
    } else if post == Some("snapshot") {
        *save = build_save_options("snapshot", immutable, report);
    } else if post == Some("readonly") || immutable || report.is_some() {
        *save = build_save_options("readonly", immutable, report);
    } else {
        *save = serde_json::Value::String("none".to_owned());
    }
    true
}

fn normalize_legacy_gate_value(gate: &mut serde_json::Value) -> bool {
    let Some(obj) = gate.as_object_mut() else {
        return false;
    };
    let mut changed = obj.remove("receipt").is_some();
    if let Some(role) = obj.remove("role") {
        if !obj.contains_key("agent") || obj.get("agent").is_some_and(serde_json::Value::is_null) {
            obj.insert("agent".to_owned(), role);
        }
        changed = true;
    }
    if let Some(save) = obj.get_mut("save") {
        changed |= normalize_legacy_save_policy(save);
    }
    if let Some(tasks) = obj.remove("tasks") {
        if obj
            .get("id")
            .and_then(serde_json::Value::as_str)
            .is_none_or(str::is_empty)
        {
            obj.insert(
                "id".to_owned(),
                serde_json::Value::String("tasks".to_owned()),
            );
        }
        if !obj.contains_key("swarm") || obj.get("swarm").is_some_and(serde_json::Value::is_null) {
            if let Some(tasks_obj) = tasks.as_object() {
                let mut swarm = serde_json::Map::new();
                swarm.insert(
                    "over".to_owned(),
                    serde_json::Value::String("spec.tasks".to_owned()),
                );
                if let Some(gates) = tasks_obj.get("gates") {
                    swarm.insert("gates".to_owned(), gates.clone());
                }
                if let Some(max_c) = tasks_obj.get("max_concurrency") {
                    swarm.insert("max_concurrency".to_owned(), max_c.clone());
                }
                obj.insert("swarm".to_owned(), serde_json::Value::Object(swarm));
                if let Some(when) = tasks_obj.get("when").filter(|v| !v.is_null()) {
                    if !obj.contains_key("when") {
                        obj.insert("when".to_owned(), when.clone());
                    }
                }
            }
        }
        changed = true;
    }
    if let Some(children) = obj
        .get_mut("gates")
        .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            changed |= normalize_legacy_gate_value(child);
        }
    }
    if let Some(swarm) = obj
        .get_mut("swarm")
        .and_then(serde_json::Value::as_object_mut)
    {
        if let Some(children) = swarm
            .get_mut("gates")
            .and_then(serde_json::Value::as_array_mut)
        {
            for child in children {
                changed |= normalize_legacy_gate_value(child);
            }
        }
        if let Some(supervisor) = swarm.get_mut("supervisor") {
            changed |= normalize_legacy_gate_value(supervisor);
        }
    }
    changed
}

/// Parse a YAML string strictly into a `WorkflowDef`.
pub fn parse_workflow(yaml: &str) -> Result<WorkflowDef, AcddError> {
    let parsed: WorkflowDef = serde_yaml::from_str(yaml).map_err(|err| {
        let msg = err.to_string();
        let acdd_err = AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid v2 workflow YAML: {msg}"),
        );
        if msg.contains("`specs`") || msg.contains("`roadmap`") {
            acdd_err.with_hint(
                "Configure 'specs' and 'roadmap' in acdd.yaml; workflow YAML files must not declare 'specs' or 'roadmap' keys",
            )
        } else {
            acdd_err
        }
    })?;
    if parsed.version != 2 {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!(
                "unsupported workflow version {}; expected version: 2",
                parsed.version
            ),
        ));
    }
    if parsed.gates.is_some() && parsed.gates_patch.is_some() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "'gates' and 'gates_patch' cannot both be declared in the same workflow layer",
        ));
    }
    if parsed.gates_patch.is_some() && matches!(parsed.inherit.as_deref(), None | Some("none")) {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            "'gates_patch' requires inheriting a parent workflow via 'inherit'",
        ));
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_persisted_json_reads_legacy_pre_ac005_profile_fields() {
        let legacy = serde_json::json!({
            "version": 2,
            "workflow_id": "code",
            "roles": {
                "builder": { "mode": "subagent", "reuse_on_reject": true, "models": [] }
            },
            "gates": [
                {
                    "id": "",
                    "tasks": {
                        "when": "tag:default",
                        "gates": [
                            { "id": "build", "role": "builder", "receipt": true, "save": { "post": "commit", "immutable": true, "archive": false, "prune": false } }
                        ]
                    }
                },
                {
                    "id": "handoff",
                    "save": { "post": null, "immutable": false, "archive": true, "prune": true, "report": ".acdd/reports/{run_id}.md" }
                }
            ]
        })
        .to_string();

        let parsed = ResolvedWorkflow::from_persisted_json(&legacy).expect("legacy profile parses");
        assert_eq!(
            serde_json::to_value(&parsed.agents["builder"].reuse).unwrap(),
            serde_json::json!("on_reject")
        );
        assert_eq!(parsed.gates[0].id, "tasks");
        let swarm = parsed.gates[0].swarm.as_ref().expect("tasks -> swarm");
        assert_eq!(
            serde_json::to_value(&swarm.over).unwrap(),
            serde_json::json!("spec.tasks")
        );
        assert_eq!(swarm.gates[0].agent.as_deref(), Some("builder"));
        assert!(matches!(
            swarm.gates[0].save,
            SavePolicy::Commit(SaveOptions {
                immutable: true,
                ..
            })
        ));
        assert!(matches!(
            parsed.gates[1].save,
            SavePolicy::Handoff(HandoffSaveConfig {
                archive: true,
                prune: true,
                ..
            })
        ));
        assert!(ResolvedWorkflow::from_persisted_json("{\"unknown_root\":1}").is_err());

        // Malformed legacy `save` objects (unknown `post`, unknown keys, non-bool flags) must fail closed.
        for bad_save in [
            serde_json::json!({ "post": "bogus" }),
            serde_json::json!({ "post": "commit", "unexpected": true }),
            serde_json::json!({ "post": "none", "immutable": "yes" }),
        ] {
            let malformed = serde_json::json!({
                "version": 2,
                "workflow_id": "code",
                "gates": [{ "id": "check", "save": bad_save }],
            })
            .to_string();
            assert!(
                ResolvedWorkflow::from_persisted_json(&malformed).is_err(),
                "malformed legacy save {bad_save} must be rejected"
            );
        }
    }
}
