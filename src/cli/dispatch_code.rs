use super::commands::{AstCommand, Command, DocsCommand, QueryCommand, SearchArgs};
use super::ctx::{parse_cli_detail, require_subsystem, CliCodeCtx};
use super::paths;
use crate::format::OutputFormat;
use crate::state_bridge::{
    AnalyzeDispatchInput, CodeCommand, CodeImpact, CodeQuery, WorkspaceServices,
};
use acdd_core::response::{
    CoverageOptions, Detail, QueryOptions, ResponsePolicy, SourceOptions, MAX_PAGE_SIZE,
};
use acdd_core::subsystems::SubsystemId;
use acdd_index::db::{reader, symbols, traversal, CodeMapReader};
use acdd_index::pipeline as writer;
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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

fn cli_page(limit: usize) -> Result<QueryOptions> {
    Ok(QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        0,
        None,
        None,
    )?)
}

fn cli_page_with_offset(
    limit: usize,
    offset: usize,
    generation: Option<String>,
) -> Result<QueryOptions> {
    Ok(QueryOptions::resolve(
        &ResponsePolicy::default(),
        Some(limit),
        offset,
        None,
        generation,
    )?)
}

fn cli_source(enabled: bool) -> Result<SourceOptions> {
    Ok(SourceOptions::resolve(
        &ResponsePolicy::default(),
        Some(enabled),
        None,
        None,
        0,
    )?)
}

fn dispatch_delta(ctx: &CliCodeCtx<'_>, modified_files: &[PathBuf]) -> Result<Value> {
    if modified_files.is_empty() {
        bail!("delta requires at least one modified file");
    }
    ctx.services.ensure_explicit_db_identity()?;
    let adapter_path = resolve_cli_adapter_path(
        ctx.root,
        None,
        ctx.has_explicit_config,
        ctx.explicit_config,
        false,
    )?;
    if ctx.has_explicit_db
        && acdd_index::db::facade::overlay::boundary_entry(ctx.root, Some(ctx.db))?.is_some()
    {
        writer::validate_code_map_target(ctx.root, ctx.db, adapter_path.as_deref())?;
        return writer::build(ctx.root, ctx.db, adapter_path.as_deref());
    }
    acdd_index::pipeline::delta_with_selection(
        ctx.root,
        ctx.db,
        modified_files,
        adapter_path.as_deref(),
        ctx.cache_dir,
    )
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
            let mode =
                serde_json::from_value::<acdd_core::contracts::model::ReadMode>(json!(mode))?;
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
            dispatch_read_with_session(ctx, &request, &page, &source)?
        }
        Command::Build {
            workspace_root: _,
            output,
            adapter: adapter_arg,
            verbose: _,
        } => {
            ctx.services.ensure_explicit_db_identity()?;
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
            writer::validate_code_map_target(ctx.root, &output_db, adapter_path.as_deref())?;
            writer::build(ctx.root, &output_db, adapter_path.as_deref())?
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
                WorkspaceServices::load_adapter(ctx.root, adapter_path.as_deref())?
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
            dispatch_delta(ctx, &modified_files)?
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
            require_subsystem(ctx.adapter, cli_group_subsystem("ast"))?;
            let session = ctx
                .services
                .open_or_rebuild_codemap(ctx.explicit_config, ctx.cache_dir)?;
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
        Command::Search(args) => dispatch_federated_search(ctx, args)?,
        Command::Query { command } => {
            require_subsystem(ctx.adapter, cli_group_subsystem("query"))?;
            let session = ctx
                .services
                .open_fresh_codemap(ctx.explicit_config, ctx.cache_dir)?;
            dispatch_query(ctx, session.reader(), command)?
        }
        Command::Docs { command } => {
            require_subsystem(ctx.adapter, cli_group_subsystem("docs"))?;
            let session = ctx
                .services
                .open_or_rebuild_codemap(ctx.explicit_config, ctx.cache_dir)?;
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
        #[cfg(feature = "lint")]
        Command::Lint(args) => return super::lint::run(ctx, args),
        #[cfg(not(feature = "lint"))]
        Command::Lint(_) => return Err(crate::state_bridge::lint_not_compiled().into()),
        Command::Score(args) => return super::score::run_score(ctx, args),
        _ => unreachable!("non-code command routed to dispatch_code"),
    };
    Ok((val, None))
}

fn dispatch_read_with_session(
    ctx: &CliCodeCtx<'_>,
    request: &acdd_index::reader::ReadRequest,
    page: &QueryOptions,
    source: &SourceOptions,
) -> Result<Value> {
    let node_ctx = ctx.services.active_node_context().ok().flatten(); // allow-discard: read works without active node context
    let run_read = |reader: Option<&CodeMapReader>| {
        acdd_index::reader::acdd_read_tool(
            ctx.root,
            acdd_index::reader::ReadConfig {
                adapter: ctx.adapter,
                lint: ctx.services.lint(),
            },
            request,
            page,
            source,
            reader,
            node_ctx.as_ref(),
        )
    };
    // The non-index fallback below swallows open errors, so fail closed on a foreign `--db` first.
    ctx.services.ensure_explicit_db_identity()?;
    if request.mode == acdd_core::contracts::model::ReadMode::Delta {
        let locked = ctx.services.open_strict_readonly_codemap()?;
        run_read(locked.as_ref().map(|s| s.reader()))
    } else if request.requires_index(ctx.adapter)? {
        let session = ctx
            .services
            .open_or_rebuild_codemap(ctx.explicit_config, ctx.cache_dir)?;
        run_read(Some(session.reader()))
    } else if ctx.db.is_file()
        && (ctx.adapter.modules.is_subsystem_enabled(SubsystemId::Code)
            || ctx.adapter.modules.is_subsystem_enabled(SubsystemId::Docs))
    {
        ctx.services
            .open_locked_codemap()
            .map_err(anyhow::Error::from)
            .and_then(|session| run_read(Some(session.reader())))
            .or_else(|_| run_read(None))
    } else {
        run_read(None)
    }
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
                ctx.services.lint_if_enabled(),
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
        } => {
            let page = cli_page_with_offset(limit, offset, generation)?;
            run_code_command(
                ctx,
                reader,
                CodeCommand::Impact(CodeImpact {
                    selector: selector.as_deref(),
                    changes: changes.as_deref(),
                    path: path.as_deref(),
                    traversal: traversal::TraversalOptions {
                        depth,
                        direction: traversal::ImpactDirection::Inbound,
                        mode: traversal::TraversalMode::Calls,
                        edge_types: None,
                        page: &page,
                    },
                }),
            )
        }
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
            run_code_command(
                ctx,
                reader,
                CodeCommand::Analyze(AnalyzeDispatchInput {
                    target: &target,
                    mode: mode.as_deref(),
                    to: to.as_deref(),
                    base: base.as_deref(),
                    include_cycles,
                    lint,
                    page: &page,
                }),
            )
        }
        QueryCommand::Sql { sql, limit } => run_code_command(
            ctx,
            reader,
            CodeCommand::Query(CodeQuery {
                operation: "sql",
                sql: Some(&sql),
                selector: None,
                path: None,
                level: None,
                min_lines: None,
                depth: 2,
                direction: traversal::ImpactDirection::Inbound,
                coverage: CoverageOptions::default(),
                page: &cli_page(limit)?,
            }),
        ),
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
            let page = cli_page_with_offset(limit, offset, generation)?;
            run_code_command(
                ctx,
                reader,
                CodeCommand::Query(CodeQuery {
                    operation: &operation,
                    sql: None,
                    selector: selector.as_deref(),
                    path: path.as_deref(),
                    level: level.as_deref(),
                    min_lines,
                    depth,
                    direction: traversal::ImpactDirection::Inbound,
                    coverage: CoverageOptions::default(),
                    page: &page,
                }),
            )
        }
    }
}

fn dispatch_federated_search(ctx: &CliCodeCtx<'_>, args: SearchArgs) -> Result<Value> {
    let SearchArgs {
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
    } = args;
    let scope: symbols::SearchScope = scope.parse()?;
    let resolved = ctx.adapter.modules.resolve();
    let (code_ok, docs_ok) = (
        resolved.contains(SubsystemId::Code),
        resolved.contains(SubsystemId::Docs),
    );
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

    let session = ctx
        .services
        .open_or_rebuild_codemap(ctx.explicit_config, ctx.cache_dir)?;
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
    let federated = |scope| {
        reader.search_federated(
            ctx.root,
            &pattern,
            &search_opts,
            &symbols::FederatedSearch {
                scope,
                include_preview,
                include_pulse: true,
                lint: ctx.services.lint_if_enabled(),
            },
        )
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
        let mut combined = federated(symbols::SearchScope::Code)?;
        for extra in [symbols::SearchScope::Rules, symbols::SearchScope::Config] {
            let sub = federated(extra)?;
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
        federated(scope)?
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

/// Resolve the subsystem that declares CLI command group `group` in the subsystem registry.
fn cli_group_subsystem(group: &str) -> SubsystemId {
    SubsystemId::for_cli_group(group)
        .unwrap_or_else(|| unreachable!("CLI command group '{group}' is declared in SUBSYSTEMS"))
}

/// Execute a shared [`CodeCommand`] and record whether it ran as SQL for presentation.
fn run_code_command(
    ctx: &CliCodeCtx<'_>,
    reader: &acdd_index::db::CodeMapReader,
    command: CodeCommand<'_>,
) -> Result<Value> {
    let (mode, value) = command.execute(&ctx.code_env(), reader)?;
    ctx.record_query_mode(mode);
    Ok(value)
}
#[cfg(test)]
mod tests {
    use super::resolve_cli_adapter_path;
    use std::path::Path;

    #[test]
    fn adapter_fallback_policy_selects_discovered_or_explicit_config() {
        let root = Path::new("/ws");
        let cfg = Path::new("/ws/acdd.yaml");
        // (has_explicit_config, fallback_to_resolved_config) -> adapter handed to the pipeline.
        for (explicit, fallback, expected) in [
            (false, false, None),
            (false, true, Some(cfg)),
            (true, false, Some(cfg)),
            (true, true, Some(cfg)),
        ] {
            let resolved =
                resolve_cli_adapter_path(root, None, explicit, Some(cfg), fallback).unwrap();
            assert_eq!(resolved.as_deref(), expected, "{explicit} {fallback}");
        }
    }
}
