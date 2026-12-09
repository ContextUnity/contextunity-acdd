use super::args::{AstCommand, Command, DocsCommand, LintCommand, QueryCommand};
use super::paths;
use crate::format::OutputFormat;
use acdd_core::config::Adapter;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::lint::{LintCategory, LintSeverity};
use acdd_core::response::{
    CoverageOptions, Detail, QueryOptions, ResponsePolicy, SourceOptions, MAX_PAGE_SIZE,
};
use acdd_core::subsystems::SubsystemId;
use acdd_index::db::{lint as db_lint, reader, symbols, traversal, CodeMapReader};
use acdd_index::pipeline as writer;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(super) struct CliCodeCtx<'a> {
    pub services: &'a crate::state_bridge::WorkspaceServices,
    pub root: &'a Path,
    pub db: &'a Path,
    pub state_db: Option<&'a Path>,
    pub adapter: &'a Adapter,
    pub explicit_config: Option<&'a Path>,
    pub has_explicit_config: bool,
    pub cache_dir: Option<&'a Path>,
    pub output_format: OutputFormat,
}

pub(super) fn looks_like_sql(value: &str) -> bool {
    value.split_whitespace().next().is_some_and(|keyword| {
        keyword.eq_ignore_ascii_case("select") || keyword.eq_ignore_ascii_case("with")
    })
}

pub(super) fn resolve_cli_adapter_path(
    root: &Path,
    adapter_arg: Option<&Path>,
    has_explicit_config: bool,
    resolved_config: Option<&Path>,
    fallback_to_resolved_config: bool,
) -> Result<Option<PathBuf>> {
    match adapter_arg {
        Some(adapter_arg) => {
            let confined = paths::confined_file(root, adapter_arg)?;
            if has_explicit_config {
                anyhow::ensure!(
                    resolved_config == Some(confined.as_path()),
                    "CLI_CONFIG_CONFLICT: --adapter and --config select different files"
                );
            }
            Ok(Some(confined))
        }
        None if fallback_to_resolved_config => Ok(resolved_config.map(Path::to_path_buf)),
        None => Ok(if has_explicit_config {
            resolved_config.map(Path::to_path_buf)
        } else {
            None
        }),
    }
}

fn parse_cli_lint_categories(categories: Option<Vec<String>>) -> Result<Option<Vec<LintCategory>>> {
    let Some(raw) = categories else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "all" {
            out.extend_from_slice(LintCategory::ALL);
        } else {
            out.push(trimmed.parse::<LintCategory>()?);
        }
    }
    Ok((!out.is_empty()).then_some(out))
}

fn cli_page(limit: usize) -> Result<QueryOptions> {
    QueryOptions::resolve(&ResponsePolicy::default(), Some(limit), 0, None, None)
}

fn cli_page_with_offset(
    limit: usize,
    offset: usize,
    generation: Option<String>,
) -> Result<QueryOptions> {
    QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        offset,
        None,
        generation,
    )
}

fn cli_source(enabled: bool) -> Result<SourceOptions> {
    SourceOptions::resolve(&ResponsePolicy::default(), Some(enabled), None, None, 0)
}

fn require_subsystem(adapter: &Adapter, id: SubsystemId) -> Result<()> {
    if !adapter.modules.is_subsystem_enabled(id) {
        return Err(AcddError::new(
            ErrorCode::FeatureDisabled,
            format!(
                "FEATURE_DISABLED: '{}' module is disabled in modules:",
                id.as_str()
            ),
        )
        .into());
    }
    Ok(())
}

pub(super) fn parse_cli_detail(detail: Option<&str>) -> Result<Option<Detail>> {
    detail
        .map(|raw| match raw.trim() {
            "compact" => Ok(Detail::Compact),
            "full" => Ok(Detail::Full),
            other => Err(anyhow::anyhow!(
                "invalid --detail '{other}'; expected 'compact' or 'full'"
            )),
        })
        .transpose()
}

pub(super) fn dispatch(ctx: &CliCodeCtx<'_>, command: Command) -> Result<(Value, Option<String>)> {
    let val = match command {
        Command::Read {
            path,
            path_flag,
            mode,
            selector,
            start_line,
            line_count,
            pattern,
            regex,
            context,
            baseline,
            include_hints,
            source_offset,
            generation,
            max_body_lines,
            leading_lines,
            detail,
        } => {
            let mode = serde_json::from_value::<acdd_core::model::ReadMode>(json!(mode))?;
            let request = acdd_index::reader::ReadRequest {
                path: path.or(path_flag),
                paths: None,
                mode,
                selector,
                start_line,
                line_count,
                pattern,
                regex,
                context,
                baseline,
                include_hints,
            };
            let source = SourceOptions::resolve_full_symbol(
                &ctx.adapter.response,
                leading_lines,
                max_body_lines,
                source_offset,
            )?;
            anyhow::ensure!(
                source.has_valid_paging_anchor(generation.as_deref()),
                "source continuation requires generation"
            );
            let parsed_detail = parse_cli_detail(detail.as_deref())?;
            let page =
                QueryOptions::resolve(&ctx.adapter.response, None, 0, parsed_detail, generation)?;
            let node_ctx = ctx.services.active_node_context().ok().flatten();
            let run_read = |reader: Option<&CodeMapReader>| {
                acdd_index::reader::acdd_read_tool(
                    ctx.root,
                    ctx.adapter,
                    &request,
                    &page,
                    &source,
                    reader,
                    node_ctx.as_ref(),
                )
            };
            if request.mode == acdd_core::model::ReadMode::Delta {
                let locked = ctx.services.open_strict_readonly_codemap();
                run_read(locked.as_ref().map(|s| s.reader()))?
            } else if request.requires_index(ctx.adapter)? {
                let session = ctx.services.open_or_rebuild_codemap(
                    ctx.db,
                    ctx.explicit_config,
                    ctx.cache_dir,
                )?;
                run_read(Some(session.reader()))?
            } else if ctx.db.is_file()
                && (ctx.adapter.modules.is_subsystem_enabled(SubsystemId::Code)
                    || ctx.adapter.modules.is_subsystem_enabled(SubsystemId::Docs))
            {
                CodeMapReader::open_locked(ctx.db, ctx.root)
                    .map_err(anyhow::Error::from)
                    .and_then(|session| run_read(Some(session.reader())))
                    .or_else(|_| run_read(None))?
            } else {
                run_read(None)?
            }
        }
        Command::Build {
            workspace_root: _,
            output,
            adapter: adapter_arg,
            verbose: _,
        } => {
            let adapter_path = resolve_cli_adapter_path(
                ctx.root,
                adapter_arg.as_deref(),
                ctx.has_explicit_config,
                ctx.explicit_config,
                true,
            )?;
            let output_db = output
                .map(|path| {
                    if path.is_absolute() {
                        path
                    } else {
                        ctx.root.join(path)
                    }
                })
                .unwrap_or_else(|| ctx.db.to_path_buf());
            writer::validate_code_map_target(ctx.root, &output_db)?;
            match ctx.cache_dir {
                Some(cache_dir) => acdd_index::pipeline::build_with_cache_dir(
                    ctx.root,
                    &output_db,
                    adapter_path.as_deref(),
                    cache_dir,
                )?,
                None => writer::build(ctx.root, &output_db, adapter_path.as_deref())?,
            }
        }
        Command::Scan {
            workspace_root: _,
            adapter: adapter_arg,
            pretty: _,
        } => {
            let adapter_path = resolve_cli_adapter_path(
                ctx.root,
                adapter_arg.as_deref(),
                ctx.has_explicit_config,
                ctx.explicit_config,
                true,
            )?;
            let scan_adapter = if adapter_path.as_deref() == ctx.explicit_config {
                ctx.adapter.clone()
            } else {
                acdd_core::config::load_adapter(ctx.root, adapter_path.as_deref())?
            };
            json!(acdd_index::scanner::scan_with_adapter(
                ctx.root,
                &scan_adapter
            )?)
        }
        Command::Delta {
            workspace_root: _,
            mut modified_files,
            modified,
        } => {
            modified_files.extend(modified);
            if modified_files.is_empty() {
                bail!("delta requires at least one modified file");
            }
            let adapter_path = resolve_cli_adapter_path(
                ctx.root,
                None,
                ctx.has_explicit_config,
                ctx.explicit_config,
                false,
            )?;
            acdd_index::pipeline::delta_with_selection(
                ctx.root,
                ctx.db,
                &modified_files,
                adapter_path.as_deref(),
                ctx.cache_dir,
            )?
        }
        Command::Ast {
            command:
                AstCommand::Grep {
                    pattern,
                    language,
                    path,
                    limit,
                },
        } => {
            require_subsystem(ctx.adapter, SubsystemId::Code)?;
            let session =
                ctx.services
                    .open_or_rebuild_codemap(ctx.db, ctx.explicit_config, ctx.cache_dir)?;
            let reader = session.reader();
            let languages = reader.resolve_ast_languages(
                ctx.root,
                ctx.adapter,
                &pattern,
                language.as_deref(),
                path.as_deref(),
            )?;
            let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
            let mut result = if (1..=MAX_PAGE_SIZE).contains(&limit) {
                reader.search_paged_languages_with_adapter(
                    ctx.root,
                    ctx.adapter,
                    &pattern,
                    &lang_refs,
                    path.as_deref(),
                    &cli_page(limit)?,
                )?
            } else {
                reader.search_languages_with_adapter(
                    ctx.root,
                    ctx.adapter,
                    &pattern,
                    &lang_refs,
                    path.as_deref(),
                    limit,
                )?
            };
            let language_label = languages.join(", ");
            result["pattern"] = json!(pattern);
            result["language"] = json!(language_label);
            if ctx.output_format == OutputFormat::Markdown {
                result["request_scope"] = json!({
                    "workspace_root": ctx.root.display().to_string(),
                    "pattern": pattern,
                    "language": language_label,
                    "path": path,
                });
            }
            result
        }
        Command::Search {
            pattern,
            scope,
            kind,
            classification,
            path,
            limit,
            exact,
            include_docs,
            include_preview,
            doc_type,
            include_excerpt,
        } => dispatch_federated_search(
            ctx,
            pattern,
            scope,
            kind,
            classification,
            path,
            limit,
            exact,
            include_docs,
            include_preview,
            doc_type,
            include_excerpt,
        )?,
        Command::Query { command } => {
            require_subsystem(ctx.adapter, SubsystemId::Code)?;
            let session =
                ctx.services
                    .open_or_rebuild_codemap(ctx.db, ctx.explicit_config, ctx.cache_dir)?;
            dispatch_query(ctx, session.reader(), command)?
        }
        Command::Docs { command } => {
            require_subsystem(ctx.adapter, SubsystemId::Docs)?;
            let session =
                ctx.services
                    .open_or_rebuild_codemap(ctx.db, ctx.explicit_config, ctx.cache_dir)?;
            let reader = session.reader();
            match command {
                DocsCommand::Check => unreachable!("handled prior to dispatch_code"),
                DocsCommand::Search {
                    query,
                    doc_type,
                    component,
                    limit,
                } => reader.search_docs_with_options(
                    &query,
                    &reader::DocSearchOptions {
                        doc_type: doc_type.as_deref(),
                        component: component.as_deref(),
                        include_excerpt: false,
                        page: &cli_page(limit)?,
                    },
                )?,
                DocsCommand::Get {
                    path_or_id,
                    section,
                    detail,
                    include_candidates,
                } => {
                    let mut options = cli_page(100)?;
                    options.detail = parse_cli_detail(detail.as_deref())?.unwrap_or(Detail::Full);
                    reader.get_doc_paged(
                        &path_or_id,
                        section.as_deref(),
                        include_candidates,
                        &options,
                    )?
                }
            }
        }
        Command::Lint {
            subcommand,
            target,
            categories,
            rule,
            severity,
            limit,
            offset,
            detail,
            generation,
            live_edit,
            staged,
            changed,
            base,
            write_allow,
            allow_file,
            list_rules,
        } => {
            if let Some(LintCommand::Eval {
                rule: eval_rules_filter,
            }) = subcommand
            {
                require_subsystem(ctx.adapter, SubsystemId::Code)?;
                let rule_ids: Option<Vec<String>> = eval_rules_filter.map(|list| {
                    list.into_iter()
                        .map(|r| r.trim().to_owned())
                        .filter(|r| !r.is_empty())
                        .collect()
                });
                let snapshot = ctx.services.open_strict_readonly_codemap();
                let val = db_lint::eval_rules(&db_lint::RuleEvalRequest {
                    reader: snapshot.as_ref().map(|s| s.reader()),
                    architecture: Some(&ctx.adapter.architecture),
                    rule_ids: rule_ids.as_deref().filter(|r| !r.is_empty()),
                    link_fn: acdd_index::linker::link_compact_with_typed_registry,
                })?;
                return Ok((val, None));
            }
            if let Some(mut live_paths) = live_edit {
                anyhow::ensure!(
                    !write_allow && allow_file.is_none(),
                    "--write-allow and --allow-file cannot be combined with --live-edit"
                );
                if let Some(t) = target.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    live_paths.insert(0, t.to_owned());
                }
                let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
                let snapshot = ctx.services.open_strict_readonly_codemap();
                let report = db_lint::evaluate_edit_pulse(&db_lint::EditPulseRequest {
                    workspace_root: ctx.root,
                    paths: &live_paths,
                    reader: snapshot.as_ref().map(|s| s.reader()),
                    architecture: Some(&ctx.adapter.architecture),
                    policy: &policy,
                    git_baseline: Some("HEAD"),
                    adapter: Some(ctx.adapter),
                    link_fn: Some(acdd_index::linker::link_compact_with_typed_registry),
                })?;
                let val = serde_json::to_value(&report)?;
                let rendered = (ctx.output_format != OutputFormat::Json).then(|| {
                    crate::format::render_for_operation(
                        &val,
                        ctx.output_format,
                        "code_map_lint",
                        None,
                        crate::format::OperationKind::Navigation,
                    )
                });
                return Ok((val, rendered));
            }
            require_subsystem(ctx.adapter, SubsystemId::Code)?;
            let parsed_categories = parse_cli_lint_categories(categories)?;
            let minimum_severity = severity
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::parse::<LintSeverity>)
                .transpose()?;
            let rule_ids: Option<Vec<String>> = rule.map(|list| {
                list.into_iter()
                    .map(|r| r.trim().to_owned())
                    .filter(|r| !r.is_empty())
                    .collect()
            });
            if list_rules {
                let snapshot = ctx.services.open_strict_readonly_codemap();
                let catalog = db_lint::rule_catalog(
                    snapshot.as_ref().map(|s| s.reader()),
                    Some(&ctx.adapter.architecture),
                    parsed_categories.as_deref(),
                    rule_ids.as_deref().filter(|r| !r.is_empty()),
                    minimum_severity,
                )?;
                let val = serde_json::to_value(&catalog)?;
                let rendered = (ctx.output_format != OutputFormat::Json).then(|| {
                    crate::format::render_for_operation(
                        &val,
                        ctx.output_format,
                        "code_map_lint",
                        None,
                        crate::format::OperationKind::Navigation,
                    )
                });
                return Ok((val, rendered));
            }
            let parsed_detail = parse_cli_detail(detail.as_deref())?;
            let page = QueryOptions::resolve(
                &ctx.adapter.response,
                Some(limit),
                offset,
                parsed_detail,
                generation.clone(),
            )?;
            let resolved_diff = crate::state_bridge::code_domain::resolve_cli_lint_diff(
                ctx.root,
                staged,
                changed,
                base.as_deref(),
            )?;
            if resolved_diff.as_ref().is_some_and(|(p, _)| p.is_empty()) {
                let cats = parsed_categories
                    .as_deref()
                    .filter(|c| !c.is_empty())
                    .unwrap_or(&LintCategory::DEFAULT_VERIFY);
                let by_category: serde_json::Map<String, Value> = cats
                    .iter()
                    .map(|c| (c.as_str().to_owned(), json!(0)))
                    .collect();
                let min_sev = minimum_severity.unwrap_or(LintSeverity::Warn);
                return Ok((
                    json!({
                        "mode": "lint",
                        "target": target.as_deref().map(str::trim).unwrap_or(""),
                        "categories": cats.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
                        "minimum_severity": min_sev.as_str(),
                        "summary": { "total": 0, "errors": 0, "warnings": 0, "rules_evaluated": 0, "by_category": Value::Object(by_category) },
                        "items": [], "total": 0, "offset": 0, "limit": page.limit, "has_more": false, "next_offset": null, "generation": "",
                    }),
                    None,
                ));
            }
            crate::state_bridge::code_domain::ensure_fresh_worktree_index(
                ctx.root,
                ctx.db,
                ctx.adapter,
                ctx.explicit_config,
                ctx.cache_dir,
                None,
            )?;
            let session = CodeMapReader::open_locked(ctx.db, ctx.root)?;
            let reader = session.reader();
            let lint_req = db_lint::LintRequest {
                target: target.as_deref().map(str::trim).filter(|s| !s.is_empty()),
                paths: resolved_diff.as_ref().map(|(p, _)| p.as_slice()),
                categories: parsed_categories.as_deref(),
                rule_ids: rule_ids.as_deref().filter(|r| !r.is_empty()),
                minimum_severity,
                architecture: Some(&ctx.adapter.architecture),
                workspace_root: Some(ctx.root),
                page: &page,
            };
            match (write_allow, allow_file.as_deref()) {
                (true, custom_path) => {
                    let (rel_path, norm) =
                        db_lint::allow::resolve_confined_allow_rel(ctx.root, custom_path)?;
                    let mut all_violations = Vec::new();
                    let mut next_offset = Some(0usize);
                    let mut scan_gen = generation;
                    while let Some(off) = next_offset {
                        let p = QueryOptions::resolve(
                            &ResponsePolicy::default(),
                            Some(100),
                            off,
                            None,
                            scan_gen.take(),
                        )?;
                        let req_page = db_lint::LintRequest {
                            page: &p,
                            ..lint_req
                        };
                        let diff = db_lint::LintDiffContext {
                            bypass_allow: true,
                            custom_allow_path: custom_path,
                            ..Default::default()
                        };
                        let resp = reader.run_lint_with_diff(&req_page, Some(&diff))?;
                        scan_gen = resp
                            .get("generation")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        if let Some(items) = resp.get("items").and_then(Value::as_array) {
                            all_violations.extend(items.iter().cloned());
                        }
                        next_offset = resp
                            .get("next_offset")
                            .and_then(Value::as_u64)
                            .map(|n| n as usize);
                    }
                    let allow_obj =
                        db_lint::allow::allow_file_from_violation_values(&all_violations);
                    crate::state_bridge::code_domain::write_lint_allow_file(
                        ctx.root, &rel_path, &allow_obj,
                    )?;
                    let diff = db_lint::LintDiffContext {
                        custom_allow_path: custom_path,
                        ..Default::default()
                    };
                    let mut resp = reader.run_lint_with_diff(&lint_req, Some(&diff))?;
                    resp["allow_baseline"] = json!({ "path": norm, "entries": allow_obj.entries.len(), "written": true });
                    resp
                }
                (false, custom_path) => {
                    if resolved_diff.is_some() || custom_path.is_some() {
                        let diff = db_lint::LintDiffContext {
                            diff_paths: resolved_diff
                                .as_ref()
                                .map_or(&[][..], |(p, _)| p.as_slice()),
                            baseline_ref: resolved_diff.as_ref().and_then(|(_, b)| b.as_deref()),
                            custom_allow_path: custom_path,
                            ..Default::default()
                        };
                        reader.run_lint_with_diff(&lint_req, Some(&diff))?
                    } else {
                        reader.run_lint(&lint_req)?
                    }
                }
            }
        }
        _ => unreachable!("non-code command routed to dispatch_code"),
    };
    Ok((val, None))
}

fn dispatch_query(
    ctx: &CliCodeCtx<'_>,
    reader: &CodeMapReader,
    command: QueryCommand,
) -> Result<Value> {
    match command {
        QueryCommand::Overview {
            aspects,
            limit,
            offset,
            generation,
        } => {
            let page = QueryOptions::resolve(
                &ResponsePolicy::default(),
                Some(limit),
                offset,
                None,
                generation.clone(),
            )?;
            crate::state_bridge::overview(
                reader,
                ctx.root,
                Some(ctx.adapter),
                aspects.as_deref(),
                None,
                &page,
            )
        }
        QueryCommand::Inspect {
            selector,
            path,
            show_doc,
            show_source,
            source_offset,
            generation,
        } => {
            let source = SourceOptions::resolve(
                &ResponsePolicy::default(),
                Some(show_source),
                None,
                None,
                source_offset,
            )?;
            anyhow::ensure!(
                source.has_valid_paging_anchor(generation.as_deref()),
                "source continuation requires restarting at source_offset=0 or providing the previous page's generation"
            );
            let page =
                QueryOptions::resolve(&ResponsePolicy::default(), Some(100), 0, None, generation)?;
            let mut result = reader.inspect_with_path_options(
                ctx.root,
                &selector,
                path.as_deref(),
                &symbols::InspectOptions {
                    show_doc,
                    source: &source,
                    coverage: CoverageOptions::default(),
                    page: &page,
                },
            )?;
            if ctx.output_format == OutputFormat::Markdown {
                result["request_scope"] = json!({
                    "workspace_root": ctx.root.display().to_string(),
                    "selector": selector,
                    "path": path,
                });
            }
            Ok(result)
        }
        QueryCommand::Search {
            pattern,
            kind,
            classification,
            path,
            limit,
        } => {
            let page = cli_page(limit)?;
            let exact = false;
            let include_docs = false;
            let parsed_classification = classification
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::parse::<acdd_core::response::SymbolClassification>)
                .transpose()?;
            let mut result = reader.search_results_with_navigation(
                ctx.root,
                &pattern,
                &symbols::SearchOptions {
                    kind: kind.as_deref(),
                    classification: parsed_classification,
                    path: path.as_deref(),
                    include_docs,
                    exact,
                    page: &page,
                },
                false,
                true,
            )?;
            if ctx.output_format == OutputFormat::Markdown {
                result["request_scope"] = json!({
                    "workspace_root": ctx.root.display().to_string(),
                    "pattern": pattern,
                    "kind": kind,
                    "classification": parsed_classification.map(acdd_core::response::SymbolClassification::as_str),
                    "path": path,
                    "exact": exact,
                    "include_docs": include_docs,
                });
            }
            Ok(result)
        }
        QueryCommand::Tests {
            selector,
            path,
            direction,
            limit,
        } => Ok(reader.tests_paged_with_path(
            &selector,
            path.as_deref(),
            &direction,
            &cli_page(limit)?,
        )?),
        QueryCommand::Impact {
            selector,
            changes,
            path,
            depth,
            limit,
            offset,
            generation,
        } => Ok(reader.impact_with_path_options(
            ctx.root,
            selector.as_deref(),
            changes.as_deref(),
            path.as_deref(),
            &traversal::TraversalOptions {
                depth,
                direction: traversal::ImpactDirection::Inbound,
                mode: traversal::TraversalMode::Calls,
                edge_types: None,
                page: &QueryOptions::resolve(
                    &ResponsePolicy::default(),
                    Some(limit),
                    offset,
                    None,
                    generation,
                )?,
            },
        )?),
        QueryCommand::Explain { selector, path } => Ok(reader.explain_with_path_options(
            ctx.root,
            &selector,
            path.as_deref(),
            &symbols::SymbolExplainOptions {
                explain: reader::ExplainOptions {
                    direction: reader::ExplainDirection::Both,
                    show_doc: true,
                    page: &cli_page(100)?,
                },
                source: &cli_source(false)?,
                coverage: CoverageOptions {
                    include_coverage: true,
                },
            },
        )?),
        QueryCommand::Remove { selector, path } => {
            Ok(reader.removal_paged_with_path(&selector, path.as_deref(), &cli_page(100)?)?)
        }
        QueryCommand::Analyze {
            target,
            mode,
            to,
            base,
            include_cycles,
            lint,
            limit,
            offset,
            generation,
        } => {
            let page = cli_page_with_offset(limit, offset, generation)?;
            crate::state_bridge::dispatch_analyze(
                reader,
                ctx.root,
                ctx.adapter,
                ctx.state_db,
                Some(ctx.db),
                &crate::state_bridge::AnalyzeDispatchInput {
                    target: &target,
                    mode: mode.as_deref(),
                    to: to.as_deref(),
                    base: base.as_deref(),
                    include_cycles,
                    lint,
                    page: &page,
                },
            )
        }
        QueryCommand::Sql { sql, limit } => Ok(reader.query_with_path_options(
            "sql",
            Some(sql.as_str()),
            None,
            &traversal::GraphQueryOptions {
                depth: 2,
                direction: traversal::ImpactDirection::Inbound,
                coverage: CoverageOptions::default(),
                page: &cli_page(limit)?,
            },
        )?),
        QueryCommand::Run {
            operation,
            selector,
            path,
            depth,
            limit,
            offset,
            generation,
            level,
            min_lines,
        } => {
            let (effective_op, effective_selector) =
                if selector.is_none() && looks_like_sql(&operation) {
                    ("sql", Some(operation.as_str()))
                } else {
                    (operation.as_str(), selector.as_deref())
                };
            let page = cli_page_with_offset(limit, offset, generation)?;
            if effective_op.trim() == "duplicates" {
                Ok(reader.duplicates_paged(
                    effective_selector,
                    path.as_deref(),
                    level.as_deref(),
                    min_lines,
                    &page,
                )?)
            } else {
                Ok(reader.query_with_path_options(
                    effective_op,
                    effective_selector,
                    path.as_deref(),
                    &traversal::GraphQueryOptions {
                        depth,
                        direction: traversal::ImpactDirection::Inbound,
                        coverage: CoverageOptions::default(),
                        page: &page,
                    },
                )?)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_federated_search(
    ctx: &CliCodeCtx<'_>,
    pattern: String,
    scope: String,
    kind: Option<String>,
    classification: Option<String>,
    path: Option<String>,
    limit: usize,
    exact: bool,
    include_docs: bool,
    include_preview: bool,
    doc_type: Option<String>,
    include_excerpt: bool,
) -> Result<Value> {
    let scope: symbols::SearchScope = scope.parse()?;
    let code_ok = ctx.adapter.modules.is_subsystem_enabled(SubsystemId::Code);
    let docs_ok = ctx.adapter.modules.is_subsystem_enabled(SubsystemId::Docs);
    match scope {
        symbols::SearchScope::Code | symbols::SearchScope::Rules | symbols::SearchScope::Config
            if !code_ok =>
        {
            bail!(
                "FEATURE_DISABLED: acdd search scope '{}' requires enabled 'code' subsystem",
                scope.as_str()
            );
        }
        symbols::SearchScope::Docs if !docs_ok => {
            bail!("FEATURE_DISABLED: acdd search scope 'docs' requires enabled 'docs' subsystem");
        }
        symbols::SearchScope::All if !code_ok && !docs_ok => {
            bail!("FEATURE_DISABLED: acdd search requires enabled 'code' or 'docs' subsystem");
        }
        _ => {}
    }

    let session =
        ctx.services
            .open_or_rebuild_codemap(ctx.db, ctx.explicit_config, ctx.cache_dir)?;
    let reader = session.reader();
    let page = cli_page(limit)?;
    let parsed_classification = classification
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse::<acdd_core::response::SymbolClassification>)
        .transpose()?;
    let scoped_path = path.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let run_docs = || {
        reader.search_docs_with_options(
            &pattern,
            &reader::DocSearchOptions {
                doc_type: doc_type.as_deref(),
                component: scoped_path,
                include_excerpt,
                page: &page,
            },
        )
    };
    let search_opts = symbols::SearchOptions {
        kind: kind.as_deref(),
        classification: parsed_classification,
        path: scoped_path,
        include_docs,
        exact,
        page: &page,
    };

    let mut result = if scope == symbols::SearchScope::Docs
        || (scope == symbols::SearchScope::All && !code_ok && docs_ok)
    {
        let docs = run_docs()?;
        let sections = docs.get("sections").cloned().unwrap_or_default();
        json!({
            "pattern": pattern,
            "scope": scope.as_str(),
            "docs": sections,
            "sections": sections,
        })
    } else if scope == symbols::SearchScope::All
        && code_ok
        && (!docs_ok || doc_type.is_some() || include_excerpt)
    {
        let mut combined = reader.search_federated(
            ctx.root,
            &pattern,
            symbols::SearchScope::Code,
            &search_opts,
            include_preview,
            true,
        )?;
        for extra in [symbols::SearchScope::Rules, symbols::SearchScope::Config] {
            let sub = reader.search_federated(
                ctx.root,
                &pattern,
                extra,
                &search_opts,
                include_preview,
                true,
            )?;
            let key = extra.as_str();
            if let Some(bucket) = sub.get(key).cloned() {
                combined[key] = bucket;
            }
        }
        if docs_ok {
            let docs = run_docs()?;
            let sections = docs.get("sections").cloned().unwrap_or_default();
            combined["docs"] = sections.clone();
            combined["sections"] = sections;
        }
        combined["scope"] = json!("all");
        combined
    } else {
        reader.search_federated(
            ctx.root,
            &pattern,
            scope,
            &search_opts,
            include_preview,
            true,
        )?
    };

    if ctx.output_format == OutputFormat::Markdown {
        result["request_scope"] = json!({
            "workspace_root": ctx.root.display().to_string(),
            "pattern": pattern,
            "scope": scope.as_str(),
            "kind": kind,
            "classification": parsed_classification.map(acdd_core::response::SymbolClassification::as_str),
            "path": path,
            "exact": exact,
            "include_docs": include_docs,
        });
    }
    Ok(result)
}
