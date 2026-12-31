//! Spec-collection entry discovery and frontmatter/scope summaries for docs and lint providers.

use super::specs_digest::{gitignored_root_rels, is_active_collection_spec_rel};
use acdd_code::store::reader::SymbolSelector;
use acdd_core::config::{Adapter, SpecConfig};
use acdd_core::contracts::ids::DocId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::walk::{nested_files_ignoring, WalkOptions};
use acdd_core::fs::ConfinedDir;
use acdd_core::path_policy::{normalize_rel_path, CompiledGlobSet};
use acdd_core::spec::schema::resolve_spec_schema;
use acdd_core::spec::SpecStatus;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct FrontmatterMeta {
    pub(super) id: Option<String>,
    pub(super) title: Option<String>,
    pub(super) scopes: Vec<String>,
}

pub(super) struct SpecCollectionEntry {
    pub(super) doc_id: DocId,
    pub(super) rel_path: String,
    pub(super) item_heading_ref: Option<String>,
    pub(super) item_ref: Option<String>,
    pub(super) explicit_scopes: Vec<String>,
    pub(super) explicit_symbols: Vec<String>,
    pub(super) is_global_fallback: bool,
    pub(super) title: String,
    pub(super) payload: Value,
}

#[cfg(feature = "lint")]
pub(super) struct SpecMemoryOverlap {
    pub(super) spec_id: acdd_core::contracts::ids::SpecId,
    pub(super) item_ref: String,
    pub(super) summary: String,
    pub(super) path: String,
}

pub(super) fn push_json_scope_values(val: Option<&Value>, out: &mut Vec<String>) {
    match val {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_owned());
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                push_json_scope_values(Some(item), out);
            }
        }
        _ => {}
    }
}

pub(super) fn is_global_wildcard(pattern: &str) -> bool {
    matches!(pattern.trim(), "**" | "*" | "**/*")
}

pub(super) fn scalar_json_preview(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(super) fn summarize_spec_item_fields(
    fields: &BTreeMap<String, Value>,
    item_schema: Option<&acdd_core::spec::schema::SpecItemSchemaDef>,
    fallback_title: &str,
) -> String {
    let mut pairs: Vec<(&str, String)> = Vec::new();
    if let Some(schema) = item_schema {
        for req_key in &schema.fields.required {
            if let Some(val) = fields.get(req_key).and_then(scalar_json_preview) {
                pairs.push((req_key.as_str(), val));
            }
        }
    }
    if pairs.is_empty() {
        for (k, v) in fields {
            if let Some(val) = scalar_json_preview(v) {
                pairs.push((k.as_str(), val));
            }
        }
    }
    match pairs.as_slice() {
        [] => fallback_title.to_owned(),
        [(_, single)] => single.clone(),
        many => many
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

pub(super) fn parse_frontmatter_metadata(markdown: &str) -> FrontmatterMeta {
    let mut meta = FrontmatterMeta::default();
    let Some(rest) = markdown
        .strip_prefix("---\n")
        .or_else(|| markdown.strip_prefix("---\r\n"))
    else {
        return meta;
    };
    let Some((header, _)) = rest.split_once("\n---") else {
        return meta;
    };
    let Ok(yaml) = serde_yaml::from_str::<Value>(header) else {
        return meta;
    };
    let non_empty_str = |key: &str| {
        yaml.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    meta.id = non_empty_str("id");
    meta.title = non_empty_str("title");
    push_json_scope_values(yaml.get("scope"), &mut meta.scopes);
    push_json_scope_values(yaml.get("owners"), &mut meta.scopes);
    meta
}

pub(super) fn candidate_matches_diff_symbols(
    explicit_symbols: &[String],
    diff_symbols: &BTreeSet<String>,
) -> bool {
    explicit_symbols.iter().any(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        let selector = SymbolSelector::new(trimmed);
        diff_symbols.iter().any(|sym| selector.matches(sym, sym))
    })
}

fn is_markdown_spec_rel(rel: &str) -> bool {
    Path::new(rel)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

fn collect_matching_spec_files(
    root: &Path,
    ignored_names: &BTreeSet<String>,
    dirs: &BTreeSet<PathBuf>,
    glob_set: &CompiledGlobSet,
    allow_acdd: bool,
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut matched: Vec<String> = dirs
        .iter()
        .flat_map(|dir| {
            nested_files_ignoring(root, dir, WalkOptions::default(), ignored_names.clone())
        })
        .filter_map(|path| {
            let rel = path.strip_prefix(root).ok()?.to_str()?;
            normalize_rel_path(rel)
        })
        .chain(gitignored_root_rels(
            root,
            ignored_names,
            dirs.iter().map(PathBuf::as_path),
        ))
        .filter(|rel| is_matching_spec_rel(rel, glob_set, allow_acdd, &predicate))
        .collect();
    matched.sort();
    matched.dedup();
    matched
}

/// Spec-glob match that keeps `.acdd/` out unless a glob names it explicitly.
fn is_matching_spec_rel(
    rel: &str,
    glob_set: &CompiledGlobSet,
    allow_acdd: bool,
    predicate: impl Fn(&str) -> bool,
) -> bool {
    (!rel.starts_with(".acdd/") || allow_acdd) && glob_set.matches(rel) && predicate(rel)
}

fn collection_dirs(cols: &BTreeMap<String, SpecConfig>, root: &Path) -> BTreeSet<PathBuf> {
    cols.values()
        .filter_map(|cfg| cfg.resolve_dirs(root).ok()) // allow-discard: skip unresolvable spec dir
        .flatten()
        .collect()
}

pub(super) fn collect_spec_collection_entries(
    workspace_root: &Path,
    worktree: &Path,
    worktree_adapter: &Adapter,
    name: &str,
) -> Result<Vec<SpecCollectionEntry>, AcddError> {
    let effective_cols = acdd_core::spec::effective_spec_collections(&worktree_adapter.specs);
    if acdd_core::spec::matching_spec_collections(&effective_cols, name).is_empty() {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("unknown spec collection 'specs.{name}'"),
        ));
    }
    let mut entries = Vec::new();
    let mut confined_roots: BTreeMap<PathBuf, Option<ConfinedDir>> = BTreeMap::new();
    for (source_root, rel) in
        spec_collection_sources(workspace_root, worktree, worktree_adapter, &effective_cols)
    {
        let Some(confined) = confined_roots
            .entry(source_root)
            .or_insert_with_key(|root| ConfinedDir::open(root).ok()) // allow-discard: skip missing or unreadable spec source root
            .as_ref()
        else {
            continue;
        };
        let Ok(text) = confined.read_utf8(&rel) else {
            continue;
        };
        let owning_col_key = acdd_core::spec::match_spec_collection(&effective_cols, &rel);
        let owning_col = owning_col_key
            .as_deref()
            .and_then(|k| effective_cols.get(k).map(|cfg| (k, cfg)));
        let Ok(doc) =
            acdd_core::spec::parse_spec_with_collections(&text, owning_col, &effective_cols)
        else {
            continue;
        };
        let belongs = acdd_core::spec::schema::spec_matches_selector(
            doc.spec.as_deref(),
            owning_col_key.as_deref(),
            name,
            &effective_cols,
        );
        if belongs && doc.status != SpecStatus::Cancelled {
            let meta = parse_frontmatter_metadata(&text);
            push_spec_document_entries(
                &mut entries,
                &doc,
                &rel,
                meta.scopes,
                owning_col,
                &effective_cols,
            );
        }
    }
    Ok(entries)
}

fn spec_collection_sources(
    workspace_root: &Path,
    worktree: &Path,
    worktree_adapter: &Adapter,
    effective_cols: &BTreeMap<String, SpecConfig>,
) -> Vec<(PathBuf, String)> {
    let col_globs: Vec<String> = effective_cols
        .values()
        .flat_map(|cfg| cfg.patterns().into_iter().map(str::to_owned))
        .collect();
    if col_globs.is_empty() {
        return Vec::new();
    }
    let glob_set = CompiledGlobSet::new(&col_globs);
    let allow_acdd = col_globs.iter().any(|g| g.starts_with(".acdd/"));
    let is_active_spec = |rel: &str| {
        is_markdown_spec_rel(rel)
            && effective_cols
                .values()
                .any(|cfg| is_active_collection_spec_rel(rel, cfg))
    };
    let ignored_names = &worktree_adapter.ignored_names;
    let worktree_matched = collect_matching_spec_files(
        worktree,
        ignored_names,
        &collection_dirs(effective_cols, worktree),
        &glob_set,
        allow_acdd,
        is_active_spec,
    );
    let mut seen_rels: BTreeSet<String> = worktree_matched.iter().cloned().collect();
    let mut sources: Vec<(PathBuf, String)> = worktree_matched
        .into_iter()
        .map(|rel| (worktree.to_path_buf(), rel))
        .collect();
    if acdd_core::fs::path_identity::canonicalize_macos_var(workspace_root)
        == acdd_core::fs::path_identity::canonicalize_macos_var(worktree)
    {
        return sources;
    }
    let primary_dirs = collection_dirs(effective_cols, workspace_root);
    let primary_dirs = primary_dirs.iter().map(PathBuf::as_path);
    for rel in gitignored_root_rels(workspace_root, ignored_names, primary_dirs) {
        if is_matching_spec_rel(&rel, &glob_set, allow_acdd, is_active_spec)
            && seen_rels.insert(rel.clone())
        {
            sources.push((workspace_root.to_path_buf(), rel));
        }
    }
    sources
}

fn is_global_scope_set(scopes: &[String]) -> bool {
    scopes.is_empty() || scopes.iter().any(|s| is_global_wildcard(s))
}

fn push_spec_document_entries(
    entries: &mut Vec<SpecCollectionEntry>,
    doc: &acdd_core::spec::SpecDocument,
    rel: &str,
    mut doc_scopes: Vec<String>,
    owning_col: Option<(&str, &SpecConfig)>,
    effective_cols: &BTreeMap<String, SpecConfig>,
) {
    let task_scopes = doc.tasks.iter().flat_map(|task| &task.scope);
    for scope in doc.owners.iter().chain(task_scopes) {
        if !doc_scopes.contains(scope) {
            doc_scopes.push(scope.clone());
        }
    }
    let title = if doc.title.trim().is_empty() {
        rel.to_owned()
    } else {
        doc.title.clone()
    };
    if !doc.items.values().any(|v| !v.is_empty()) {
        entries.push(SpecCollectionEntry {
            doc_id: DocId::from_trusted(doc.id.clone()),
            rel_path: rel.to_owned(),
            item_heading_ref: None,
            item_ref: None,
            is_global_fallback: is_global_scope_set(&doc_scopes),
            explicit_scopes: doc_scopes,
            explicit_symbols: Vec::new(),
            title: title.clone(),
            payload: json!({
                "spec_id": doc.id,
                "id": doc.id,
                "title": title,
                "path": rel,
                "status": doc.status,
            }),
        });
        return;
    }
    let resolved_schema = resolve_spec_schema(doc.spec.as_deref(), owning_col, effective_cols).ok(); // allow-discard: optional schema for item enrichment
    for (item_col_key, items_vec) in &doc.items {
        let item_schema = resolved_schema
            .as_ref()
            .and_then(|s| s.items.get(item_col_key));
        for spec_item in items_vec
            .iter()
            .filter(|item| item.status != SpecStatus::Cancelled)
        {
            let mut item_scopes = Vec::new();
            push_json_scope_values(spec_item.fields.get("scope"), &mut item_scopes);
            push_json_scope_values(spec_item.fields.get("owners"), &mut item_scopes);
            let mut explicit_symbols = Vec::new();
            push_json_scope_values(spec_item.fields.get("symbols"), &mut explicit_symbols);
            let explicit_scopes = if item_scopes.is_empty() {
                doc_scopes.clone()
            } else {
                item_scopes
            };
            let item_ref = spec_item.item_ref.as_str();
            let summary =
                summarize_spec_item_fields(&spec_item.fields, item_schema, title.as_str());
            entries.push(SpecCollectionEntry {
                doc_id: DocId::from_trusted(doc.id.clone()),
                rel_path: rel.to_owned(),
                item_heading_ref: Some(format!("{}: {item_ref}", spec_item.item)),
                item_ref: Some(item_ref.to_owned()),
                is_global_fallback: is_global_scope_set(&explicit_scopes),
                explicit_scopes,
                explicit_symbols,
                title: summary.clone(),
                payload: json!({
                    "spec_id": doc.id,
                    "ref": item_ref,
                    "summary": summary,
                    "path": rel,
                    "status": spec_item.status,
                }),
            });
        }
    }
}

#[cfg(feature = "lint")]
pub(super) fn collect_memory_owner_overlaps(
    workspace_root: &Path,
    worktree: &Path,
    worktree_adapter: &Adapter,
    target_paths: &[String],
    target_symbols: &BTreeSet<String>,
) -> Vec<SpecMemoryOverlap> {
    if target_paths.is_empty() && target_symbols.is_empty() {
        return Vec::new();
    }
    let Ok(entries) =
        collect_spec_collection_entries(workspace_root, worktree, worktree_adapter, "memories")
    else {
        return Vec::new();
    };
    let mut overlaps = Vec::new();
    for entry in entries {
        let non_global_scopes: Vec<String> = entry
            .explicit_scopes
            .into_iter()
            .filter(|s| !is_global_wildcard(s))
            .collect();
        let scope_hit = !target_paths.is_empty()
            && !non_global_scopes.is_empty()
            && acdd_core::path_policy::scopes_overlap(target_paths, &non_global_scopes);
        let symbol_hit = !target_symbols.is_empty()
            && candidate_matches_diff_symbols(&entry.explicit_symbols, target_symbols);
        if scope_hit || symbol_hit {
            if let Ok(spec_id) = acdd_core::contracts::ids::SpecId::new(entry.doc_id.as_str()) {
                overlaps.push(SpecMemoryOverlap {
                    spec_id,
                    item_ref: entry
                        .item_ref
                        .unwrap_or_else(|| entry.doc_id.as_str().to_owned()),
                    summary: entry.title,
                    path: entry.rel_path,
                });
            }
        }
    }
    overlaps
}
