//! Host `DocsDomainProvider` (`domain_id = "docs"`) implementation.

mod invariants;
mod local_lint;
mod ranking;
mod specs_check;
mod walk;

use self::invariants::{
    collect_fallback_db_invariants, collect_filesystem_invariants, collect_scoped_db_invariants,
    InvariantFilter,
};
use self::local_lint::read_local_lint_metadata;
use self::ranking::{
    build_doc_id_tokens, classify_path_candidate, first_markdown_heading, is_archived_doc_rel,
    rank_and_budget_candidates, RankedDocCandidate,
};
use self::specs_check::{
    check_required_specs, docs_specs_input_schema, parse_docs_specs_params,
    resolve_target_spec_collections,
};
use self::walk::{collect_scoped_agents_md, compute_docs_digest};
use super::common::{
    code_provider_for, has_code_index_candidate, resolve_worktree_adapter,
    unsupported_domain_action, DOCS_INSTRUCTIONS_DIRECTIVE,
};
use super::spec_collection::{collect_spec_collection_entries, parse_frontmatter_metadata};
use super::specs_digest::{collect_profile_dir_files, combine_file_hashes, compute_specs_digest};
use acdd_core::config::Adapter;
use acdd_core::contracts::schema::SchemaDef;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::file_roles::{FileRoleClassifier, FileRoleConfig};
use acdd_core::format::json::estimate_json_bytes;
use acdd_core::fs::{workspace_paths::is_doc_path, ConfinedDir};
use acdd_core::path_policy::{expand_glob_braces, CompiledGlobSet};
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, ContextLensReqWire, ContextLensRespWire,
    EffectiveAdapterWire,
};
use acdd_core::ports::{
    CheckCapability, ContextCapability, ContextScopeMode, DomainActionReq, DomainActionResult,
    DomainCapabilities, DomainCheckOutcome, DomainCheckReq, DomainContextReq, DomainProvider,
    FreshnessObservation,
};
use acdd_core::subsystems::SubsystemId;
use acdd_state::context::budget::pack_json_lens;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

enum LinksScope {
    NoDocsInScope,
    FullRepo,
    Scoped(Vec<String>),
}

/// Host `docs` domain provider exposing `paths.<name>`, `specs.<name>`, `docs.links`, `docs.specs`, `docs.invariants`, and `docs.workspace_config`.
pub(crate) struct DocsDomainProvider {
    root: PathBuf,
    config: Adapter,
    code_db: Option<PathBuf>,
}

impl DocsDomainProvider {
    /// Construct a `DocsDomainProvider` bound to `root`, workspace `config`, and an optional explicit `code_db` path.
    pub fn with_code_db(
        root: PathBuf,
        config: Adapter,
        _lint: acdd_code::lint_contract::ArchitectureConfig,
        code_db: Option<PathBuf>,
    ) -> Self {
        Self {
            root,
            config,
            code_db,
        }
    }

    fn resolve_links_scope(req: &DomainCheckReq) -> LinksScope {
        let mut scoped_docs: Vec<String> = Vec::new();
        for rel in req.admitted_scope.iter().chain(&req.changed_paths) {
            let expanded = expand_glob_braces(rel);
            let matches_docs = expanded.iter().any(|v| {
                is_doc_path(v)
                    || v.contains('*')
                    || v.contains('?')
                    || v.contains('[')
                    || req.worktree.join(v).is_dir()
            });
            if matches_docs {
                scoped_docs.push(rel.clone());
            }
        }
        if !req.admitted_scope.is_empty() && scoped_docs.is_empty() {
            LinksScope::NoDocsInScope
        } else if scoped_docs.is_empty() {
            LinksScope::FullRepo
        } else {
            LinksScope::Scoped(scoped_docs)
        }
    }

    fn compute_scoped_docs_digest(req: &DomainCheckReq, scope: &LinksScope) -> String {
        match scope {
            LinksScope::NoDocsInScope => combine_file_hashes(&BTreeMap::new()),
            LinksScope::FullRepo => compute_docs_digest(&req.worktree, None, &req.path_policy),
            LinksScope::Scoped(patterns) => {
                compute_docs_digest(&req.worktree, Some(patterns.as_slice()), &req.path_policy)
            }
        }
    }

    fn run_links_check(req: &DomainCheckReq) -> Result<DomainCheckOutcome> {
        let scope = Self::resolve_links_scope(req);
        let live_digest = Self::compute_scoped_docs_digest(req, &scope);
        let (checked_count, errors) = match &scope {
            LinksScope::NoDocsInScope => {
                return Ok(DomainCheckOutcome::Passed {
                    summary: "docs.links: no markdown files in admitted_scope".to_owned(),
                    diagnostics: Vec::new(),
                    execution_digest_salt: Some(format!("docs_live={live_digest}")),
                });
            }
            LinksScope::FullRepo => acdd_core::markdown::collect_link_errors(&req.worktree, None)?,
            LinksScope::Scoped(patterns) => {
                acdd_core::markdown::collect_link_errors(&req.worktree, Some(patterns.as_slice()))?
            }
        };

        if errors.is_empty() {
            Ok(DomainCheckOutcome::Passed {
                summary: format!("docs.links verified {checked_count} markdown file(s)"),
                diagnostics: Vec::new(),
                execution_digest_salt: Some(format!("docs_live={live_digest}")),
            })
        } else {
            Ok(DomainCheckOutcome::Failed {
                summary: format!("docs.links found {} broken link/anchor(s)", errors.len()),
                diagnostics: errors,
            })
        }
    }

    fn run_specs_check(&self, params: &Value, req: &DomainCheckReq) -> Result<DomainCheckOutcome> {
        let parsed = parse_docs_specs_params(params)?;
        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        let effective_cols = acdd_core::spec::effective_spec_collections(&worktree_adapter.specs);
        let target_cols = resolve_target_spec_collections(&parsed, &effective_cols)?;
        let live_digest = compute_specs_digest(
            &req.worktree,
            &worktree_adapter,
            params,
            req,
            "__docs_specs_meta__",
        );
        let mut diagnostics = Vec::new();
        let (scanned, _scan_failed) = acdd_core::spec::validate::scan_collection_specs(
            &req.worktree,
            &worktree_adapter,
            &mut diagnostics,
        );
        let active_docs: Vec<acdd_core::spec::SpecDocument> =
            scanned.iter().map(|s| s.doc.clone()).collect();
        let mut warnings = Vec::new();
        let ctx = acdd_core::spec::validate::SpecCheckCtx {
            root: &req.worktree,
            adapter: &worktree_adapter,
            overlay: &acdd_core::spec::overlay::NoopRuntimeOverlay,
            active_docs: &active_docs,
        };
        for item in &scanned {
            acdd_core::spec::validate::validate_spec_static_checks(
                &ctx,
                item.col.as_ref(),
                &item.rel_path,
                &item.doc,
                true,
                &mut diagnostics,
                &mut warnings,
            );
        }
        let failures: Vec<String> = diagnostics
            .iter()
            .filter(|d| d.status == "fail")
            .map(|d| format!("[{}] {}: {}", d.code, d.path, d.message))
            .collect();
        if !failures.is_empty() {
            return Ok(DomainCheckOutcome::Failed {
                summary: format!("docs.specs found {} validation failure(s)", failures.len()),
                diagnostics: failures,
            });
        }
        if parsed.required {
            if let Some(diag) =
                check_required_specs(&req.worktree, req, &target_cols, &effective_cols)
            {
                return Ok(DomainCheckOutcome::Failed {
                    summary: diag.clone(),
                    diagnostics: vec![diag],
                });
            }
        }
        Ok(DomainCheckOutcome::Passed {
            summary: format!("docs.specs validated {} document(s)", scanned.len()),
            diagnostics: Vec::new(),
            execution_digest_salt: Some(format!("specs_live={live_digest}")),
        })
    }

    fn provide_paths_lens(&self, name: &str, req: &DomainContextReq) -> Result<Value> {
        let owner_agents = if name == "instructions" {
            collect_scoped_agents_md(&req.worktree, &req.admitted_scope, &req.path_policy)
        } else {
            BTreeMap::new()
        };
        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        let roles = FileRoleClassifier::new(FileRoleConfig::from_adapter(&worktree_adapter));
        let lens_globs = CompiledGlobSet::new(&req.lens_globs);
        let matched = walk::collect_matching_worktree_files_for_globs(
            &req.worktree,
            &req.lens_globs,
            |rel| {
                !is_archived_doc_rel(&roles, rel)
                    && (name != "adrs" || rel != "docs/adr/README.md")
                    && lens_globs.matches(rel)
            },
        );
        let mut candidates = Vec::with_capacity(matched.len());
        let confined = ConfinedDir::open(&req.worktree).ok(); // allow-discard: skip missing or unreadable worktree root
        for (_, rel) in matched {
            let Some(Ok(text)) = confined.as_ref().map(|dir| dir.read_utf8(&rel)) else {
                continue;
            };
            let meta = parse_frontmatter_metadata(&text);
            let title = meta
                .title
                .clone()
                .or_else(|| first_markdown_heading(&text))
                .unwrap_or_else(|| rel.clone());
            let (explicit_scopes, is_global_fallback, priority_bonus) =
                classify_path_candidate(&rel, &meta.scopes, &owner_agents);
            let id_tokens = build_doc_id_tokens(&rel, meta.id.as_deref());
            let payload = if name == "instructions" {
                json!({ "path": rel })
            } else {
                json!({ "title": title, "path": rel })
            };
            candidates.push(RankedDocCandidate {
                rel_path: rel,
                item_heading_ref: None,
                explicit_scopes,
                explicit_symbols: Vec::new(),
                is_global_fallback,
                id_tokens,
                title: (name != "instructions").then_some(title),
                priority_bonus,
                payload,
            });
        }
        let directive_bytes = if name == "instructions" {
            ",\"directive\":".len() + estimate_json_bytes(&DOCS_INSTRUCTIONS_DIRECTIVE)
        } else {
            0
        };
        let item_budget = req.max_bytes.saturating_sub(directive_bytes);
        let mut budgeted = rank_and_budget_candidates(
            &self.root,
            self.code_db.as_deref(),
            &worktree_adapter,
            name,
            candidates,
            req,
            item_budget,
        )?;
        if name == "instructions" {
            budgeted["directive"] = json!(DOCS_INSTRUCTIONS_DIRECTIVE);
        }
        Ok(budgeted)
    }

    fn provide_specs_lens(&self, name: &str, req: &DomainContextReq) -> Result<Value> {
        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        let entries = collect_spec_collection_entries(
            &req.workspace_root,
            &req.worktree,
            &worktree_adapter,
            name,
        )?;
        let candidates: Vec<RankedDocCandidate> = entries
            .into_iter()
            .map(|entry| {
                let mut id_tokens =
                    build_doc_id_tokens(&entry.rel_path, Some(entry.doc_id.as_str()));
                if let Some(item_ref) = entry.item_ref.as_deref() {
                    let full_ref = format!("{}#{item_ref}", entry.doc_id);
                    if !id_tokens.iter().any(|t| t == &full_ref) {
                        id_tokens.push(full_ref);
                    }
                    if !id_tokens.iter().any(|t| t == item_ref) {
                        id_tokens.push(item_ref.to_owned());
                    }
                }
                RankedDocCandidate {
                    rel_path: entry.rel_path,
                    item_heading_ref: entry.item_heading_ref,
                    explicit_scopes: entry.explicit_scopes,
                    explicit_symbols: entry.explicit_symbols,
                    is_global_fallback: entry.is_global_fallback,
                    id_tokens,
                    title: Some(entry.title),
                    priority_bonus: 0,
                    payload: entry.payload,
                }
            })
            .collect();
        rank_and_budget_candidates(
            &self.root,
            self.code_db.as_deref(),
            &worktree_adapter,
            name,
            candidates,
            req,
            req.max_bytes,
        )
    }

    fn provide_invariants(&self, req: &DomainContextReq) -> Result<Value> {
        let mut items: Vec<Value> = Vec::new();
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        let effective_cols = acdd_core::spec::effective_spec_collections(&worktree_adapter.specs);
        let default_docs_globs = [
            "docs/**".to_owned(),
            "AGENTS.md".to_owned(),
            "README.md".to_owned(),
        ];
        let docs_globs = CompiledGlobSet::new(if req.lens_globs.is_empty() {
            &default_docs_globs
        } else {
            req.lens_globs.as_slice()
        });
        let roles = FileRoleClassifier::new(FileRoleConfig::from_adapter(&worktree_adapter));
        let filter = InvariantFilter {
            docs_globs: &docs_globs,
            effective_cols: &effective_cols,
            roles: &roles,
        };
        let mut enforced_ids =
            read_local_lint_metadata(&req.worktree, &worktree_adapter).enforced_ids;
        if has_code_index_candidate(&self.root, &req.worktree, self.code_db.as_deref()) {
            let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
            match client.call(&CodeRequest::ContextLens {
                req: ContextLensReqWire::DocsInvariantsEnrich {
                    workspace_root: self.root.clone(),
                    worktree: req.worktree.clone(),
                    admitted_scope: req.admitted_scope.clone(),
                    fallback_limit: 64,
                    adapter: EffectiveAdapterWire::from_adapter(&worktree_adapter),
                },
            }) {
                Ok(CodeResponse::ContextLens(ContextLensRespWire::DocsInvariantsEnrich {
                    has_index,
                    direct,
                    fallback,
                    enforced_ids: remote_enforced,
                })) => {
                    enforced_ids.extend(remote_enforced);
                    if has_index {
                        if !req.admitted_scope.is_empty() {
                            collect_scoped_db_invariants(
                                direct,
                                &filter,
                                &enforced_ids,
                                &mut seen,
                                &mut items,
                            );
                        }
                        if req.admitted_scope.is_empty() || items.is_empty() {
                            collect_fallback_db_invariants(
                                fallback,
                                &filter,
                                &enforced_ids,
                                &mut seen,
                                &mut items,
                            );
                        }
                    }
                }
                Err(err) if err.code == ErrorCode::SiblingBinaryMissing => {}
                Err(err) => return Err(err.into()),
                other => {
                    return Err(anyhow::anyhow!(
                        "unexpected docs_invariants_enrich response: {other:?}"
                    ));
                }
            }
        }

        if items.is_empty() {
            collect_filesystem_invariants(
                &req.worktree,
                &filter,
                &enforced_ids,
                &mut seen,
                &mut items,
            );
        }

        let total = items.len();
        let scored: Vec<(u64, Value)> = items
            .into_iter()
            .enumerate()
            .map(|(idx, item)| {
                let scoped =
                    u64::from(item.get("scope_match").and_then(Value::as_bool) == Some(true))
                        * 4_000;
                let enforced =
                    u64::from(item.get("enforced").and_then(Value::as_bool) == Some(true)) * 2_000;
                (
                    500 + scoped + enforced + u64::try_from(total - idx).unwrap_or(1),
                    item,
                )
            })
            .collect();
        Ok(pack_json_lens(
            [("kind", json!("invariants"))],
            scored.into_iter(),
            req.max_bytes,
        )
        .0)
    }

    fn provide_workspace_config(&self, req: &DomainContextReq) -> Result<Value> {
        use acdd_state::usecases::lifecycle::next_spec_id_for_prefix;
        use acdd_state::usecases::queries::max_spec_numbers_readonly;

        let worktree_adapter = resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
        // allow-discard: optional state DB; file-only spec numbering
        let state_db_path = super::common::resolve_effective_state_db_with_fallback(
            &req.worktree,
            None,
            &worktree_adapter,
        )
        .ok()
        .filter(|p| p.is_file());
        let prefix_keys: Vec<(String, String)> = worktree_adapter
            .specs
            .iter()
            .flat_map(|(col_name, col_cfg)| {
                col_cfg
                    .prefixes
                    .iter()
                    .map(move |prefix| (col_name.clone(), prefix.clone()))
            })
            .collect();
        let db_max_map = state_db_path
            .as_deref()
            .map(|p| max_spec_numbers_readonly(p, &prefix_keys))
            .unwrap_or_default();

        let mut specs_json = serde_json::Map::new();
        for (col_name, col_cfg) in &worktree_adapter.specs {
            let mut next_ids = serde_json::Map::new();
            for prefix in &col_cfg.prefixes {
                let db_max = db_max_map.get(&(col_name.clone(), prefix.clone())).copied();
                let next_id =
                    next_spec_id_for_prefix(&req.worktree, col_name, col_cfg, prefix, db_max)?;
                next_ids.insert(prefix.clone(), json!(next_id));
            }
            specs_json.insert(
                col_name.clone(),
                json!({
                    "base": col_cfg.effective_builtin_base(Some(col_name)),
                    "roadmap": col_cfg.effective_roadmap(Some(col_name)),
                    "patterns": col_cfg.patterns(),
                    "default_draft_dir": col_cfg.default_draft_dir(),
                    "prefixes": col_cfg.prefixes,
                    "digits": col_cfg.digits,
                    "workflow": col_cfg.workflow,
                    "next_ids": next_ids,
                }),
            );
        }

        let mut available_workflows: BTreeSet<String> =
            ["base", "code", "debloat", "documentation"]
                .into_iter()
                .map(str::to_owned)
                .collect();
        for p in collect_profile_dir_files(
            &req.worktree,
            &worktree_adapter.ignored_names,
            &worktree_adapter.workflows_dirs,
            2,
        ) {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if matches!(ext, "yaml" | "yml") {
                if let Ok(rel) = p.strip_prefix(&req.worktree) {
                    available_workflows.insert(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }

        let mut payload = json!({
            "specs": specs_json,
            "docs_roots": worktree_adapter.docs,
            "workflows_dirs": worktree_adapter.workflows_dirs,
            "available_workflows": available_workflows,
            "architecture_zones": read_local_lint_metadata(&req.worktree, &worktree_adapter).zones,
            "limits": {
                "max_metadata_bytes": worktree_adapter.limits.max_metadata_bytes,
            },
            "modules": {
                "preset": worktree_adapter.modules.preset,
                "enabled": worktree_adapter.modules.enabled,
                "disabled": worktree_adapter.modules.disabled,
                "domains": worktree_adapter.modules.domains,
            },
        });
        if estimate_json_bytes(&payload) > req.max_bytes {
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("architecture_zones");
            }
        }
        Ok(payload)
    }
}

impl DomainProvider for DocsDomainProvider {
    fn domain_id(&self) -> &str {
        SubsystemId::Docs.as_str()
    }

    fn capabilities(&self) -> DomainCapabilities {
        let decl = SubsystemId::Docs.decl();
        DomainCapabilities {
            actions: Vec::new(),
            checks: decl
                .checks
                .iter()
                .map(|check| CheckCapability {
                    name: check.name.to_owned(),
                    input_schema: match check.name {
                        "specs" => docs_specs_input_schema(),
                        "links" => SchemaDef::object(),
                        other => unreachable!("docs check '{other}' has no schema binding"),
                    },
                    observes_changed_paths: check.observes_changed_paths,
                })
                .collect(),
            context: decl
                .lenses
                .iter()
                .map(|&name| match name {
                    "invariants" => ContextCapability {
                        name: name.to_owned(),
                        scope_mode: ContextScopeMode::Admitted,
                        default_paths_key: Some("docs".to_owned()),
                        input_schema: SchemaDef::object(),
                    },
                    "workspace_config" => ContextCapability::simple(name),
                    other => unreachable!("docs lens '{other}' has no scope binding"),
                })
                .collect(),
            supports_collection_context: true,
            tools: Vec::new(),
        }
    }

    fn execute_action(
        &self,
        action: &str,
        _params: &Value,
        _idempotency_key: &str,
        _req: &DomainActionReq,
    ) -> std::result::Result<DomainActionResult, AcddError> {
        unsupported_domain_action(SubsystemId::Docs.as_str(), action)
    }

    fn run_check(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> std::result::Result<DomainCheckOutcome, AcddError> {
        match check {
            "links" => Self::run_links_check(req),
            "specs" => self.run_specs_check(params, req),
            _ => Err(unknown_docs_check(check)),
        }
        .map_err(|e| super::to_acdd_err(e, ErrorCode::GateVerificationFailed))
    }

    fn observe_freshness(
        &self,
        check: &str,
        params: &Value,
        req: &DomainCheckReq,
    ) -> std::result::Result<FreshnessObservation, AcddError> {
        let res: Result<FreshnessObservation> = (|| match check {
            "links" => {
                let scope = Self::resolve_links_scope(req);
                let docs_digest = Self::compute_scoped_docs_digest(req, &scope);
                Ok(FreshnessObservation::Passed {
                    index_generation: None,
                    execution_digest_salt: Some(format!("docs_live={docs_digest}")),
                })
            }
            "specs" => {
                let parsed = parse_docs_specs_params(params)?;
                let worktree_adapter =
                    resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?;
                let effective_cols =
                    acdd_core::spec::effective_spec_collections(&worktree_adapter.specs);
                resolve_target_spec_collections(&parsed, &effective_cols)?;
                let digest = compute_specs_digest(
                    &req.worktree,
                    &worktree_adapter,
                    params,
                    req,
                    "__docs_specs_meta__",
                );
                Ok(FreshnessObservation::Passed {
                    index_generation: None,
                    execution_digest_salt: Some(format!("specs_live={digest}")),
                })
            }
            _ => Err(unknown_docs_check(check)),
        })();
        res.map_err(|e| super::to_acdd_err(e, ErrorCode::GateVerificationFailed))
    }

    fn provide_context(
        &self,
        lens: &str,
        req: &DomainContextReq,
    ) -> std::result::Result<Value, AcddError> {
        if let Some(name) = lens.strip_prefix("paths.") {
            return self
                .provide_paths_lens(name, req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable));
        }
        if let Some(name) = lens.strip_prefix("specs.") {
            return self
                .provide_specs_lens(name, req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable));
        }
        match lens {
            "invariants" => self
                .provide_invariants(req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable)),
            "workspace_config" => self
                .provide_workspace_config(req)
                .map_err(|e| super::to_acdd_err(e, ErrorCode::DomainCapabilityUnavailable)),
            "instructions" => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "legacy context lens 'docs.instructions' was removed; use 'paths.instructions'",
            )),
            "adrs" => Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "legacy context lens 'docs.adrs' was removed; use 'paths.adrs'",
            )),
            _ => Err(AcddError::new(
                ErrorCode::DomainCapabilityUnavailable,
                format!("unknown docs context lens 'docs.{lens}'"),
            )),
        }
    }
}

fn unknown_docs_check(check: &str) -> anyhow::Error {
    AcddError::new(
        ErrorCode::DomainCapabilityUnavailable,
        format!("unknown docs check 'docs.{check}'"),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::super::common::{
        commit_and_add_linked_worktree, init_primary_and_linked_worktree, test_git,
    };
    use super::*;
    use acdd_core::contracts::ids::{GateId, NodeCursor, RunId};
    use acdd_core::path_policy::WorkspacePathPolicy;

    #[test]
    fn docs_memories_sealed_section_edge_outranks_unlinked_on_primary_and_linked_worktrees() {
        let (_cleanup, primary, linked) = init_primary_and_linked_worktree("acdd-docs-rank");
        std::fs::create_dir_all(primary.join("src/billing")).expect("mkdir billing");
        std::fs::create_dir_all(primary.join("docs/memories")).expect("mkdir memories");
        std::fs::write(
            primary.join("acdd.yaml"),
            "roots:\n  - src\ndocs:\n  - docs/memories\nspecs:\n  memories:\n    path: docs/memories\n    base: memory\n    roadmap: false\n",
        )
        .expect("cfg");
        std::fs::write(
            primary.join("src/billing/mod.rs"),
            "pub fn refund() -> u32 { 1 }\npub fn charge() -> u32 { 2 }\n",
        )
        .expect("billing");
        std::fs::write(
            primary.join("docs/memories/edge_boost.md"),
            "---\nid: MEM-1\ntitle: Billing Memory\nspec: memories\nstatus: active\nowners:\n  - src/billing/**\n---\n\n### rule: alpha-unlinked\n```yaml\nscope:\n  - src/billing/**\nstatement: Unlinked rule.\nstatus: active\nevidence:\n  - src/billing/mod.rs\n```\n\nUnrelated prose.\n\n### rule: zeta-edge-linked\n```yaml\nscope:\n  - src/billing/**\nstatement: Linked rule.\nstatus: active\nevidence:\n  - src/billing/mod.rs\n```\n\nSee [`charge`](../../src/billing/mod.rs).\n",
        )
        .expect("memory");
        commit_and_add_linked_worktree(&primary, &linked);

        let prov_primary = code_provider_for(&primary, &primary, None);
        match prov_primary
            .call(&CodeRequest::Build { output: None })
            .expect("primary build")
        {
            CodeResponse::Build { .. } => {}
            other => panic!("unexpected build resp: {other:?}"),
        }

        let adapter = acdd_core::config::load_adapter(&primary, None).expect("adapter");
        let docs_provider = DocsDomainProvider {
            root: primary.clone(),
            config: adapter,
            code_db: None,
        };
        let assert_zeta_leads = |wt: &PathBuf, label: &str| {
            let req = DomainContextReq {
                run_id: RunId::new("r1").unwrap(),
                node_cursor: NodeCursor::root(vec![GateId::new("build").unwrap()]).unwrap(),
                gate_id: GateId::new("build").unwrap(),
                workspace_root: primary.clone(),
                worktree: wt.clone(),
                admitted_scope: vec!["src/billing/**".to_owned()],
                target: None,
                max_bytes: 8192,
                path_policy: WorkspacePathPolicy::default(),
                baseline_ref: Some("HEAD".to_owned()),
                candidate_tree: None,
                candidate_object_dir: None,
                rejected_claim_trees: Vec::new(),
                reserved_task_scopes: Vec::new(),
                lens_globs: Vec::new(),
                citation_text: None,
                params: Value::Null,
            };
            let out = docs_provider
                .provide_context("specs.memories", &req)
                .expect("specs.memories");
            let items = out["items"].as_array().expect("items");
            let pos = |needle: &str| {
                items
                    .iter()
                    .position(|v| v["ref"].as_str() == Some(needle))
                    .unwrap_or_else(|| panic!("{label}: missing {needle} in {items:?}"))
            };
            assert!(
                pos("zeta-edge-linked") < pos("alpha-unlinked"),
                "{label}: expected zeta-edge-linked before alpha-unlinked in {items:?}"
            );
        };

        std::fs::write(
            primary.join("src/billing/mod.rs"),
            "pub fn refund() -> u32 { 1 }\npub fn charge() -> u32 { 9 }\n",
        )
        .expect("primary edit");
        assert_zeta_leads(&primary, "primary");
        test_git(&primary, &["checkout", "--", "src/billing/mod.rs"]);

        std::fs::write(
            linked.join("src/billing/mod.rs"),
            "pub fn refund() -> u32 { 1 }\npub fn charge() -> u32 { 10 }\n",
        )
        .expect("linked edit");
        let prov_linked = code_provider_for(&primary, &linked, None);
        match prov_linked
            .call(&CodeRequest::Delta {
                modified: vec!["src/billing/mod.rs".to_owned()],
                adapter: None,
            })
            .expect("linked delta")
        {
            CodeResponse::Delta { .. } => {}
            other => panic!("unexpected delta resp: {other:?}"),
        }
        assert_zeta_leads(&linked, "linked");
    }
}
