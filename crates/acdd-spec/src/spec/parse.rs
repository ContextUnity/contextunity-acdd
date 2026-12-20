//! Spec Markdown/YAML parsing: frontmatter, item-block location, projected fields, and schema validation.

use super::types::{
    default_contract_revision, RepoEntry, SpecCoreFrontmatter, SpecDocument, SpecItem, SpecStatus,
    Subtask, TaskCoreYaml, TaskSpec, CORE_ITEM_FIELDS, CORE_SPEC_FIELDS,
};
use crate::deltas::{is_safe_path_segment_id, validate_spec_deltas};
use crate::frontmatter::split_frontmatter_required;
use crate::schema::{
    builtin_contract_schema, builtin_spec_schema, resolve_spec_schema, SpecItemSchemaDef,
    SpecSchemaDef,
};
use crate::types::ExtendedScopeEntry;
use acdd_core::config::SpecConfig;
use acdd_core::contracts::ids::TaskRef;
use acdd_core::contracts::schema::suggest_similar_key;
use acdd_core::errors::{AcddError, ErrorCode, DIAG_SPEC_ITEM_UNKNOWN};
use acdd_core::markdown::{parse_atx_heading, FenceLine, FenceTracker};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn parse_yaml_mapping(
    raw_yaml: &str,
    context_label: &str,
) -> Result<serde_yaml::Mapping, AcddError> {
    let val: serde_yaml::Value = serde_yaml::from_str(raw_yaml).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("invalid YAML in {context_label}: {err}"),
        )
    })?;
    match val {
        serde_yaml::Value::Mapping(map) => Ok(map),
        _ => Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("{context_label} YAML must be a mapping"),
        )),
    }
}

fn split_yaml_mapping(
    raw_yaml: &str,
    core_keys: &[&str],
    context_label: &str,
) -> Result<(serde_yaml::Mapping, BTreeMap<String, Value>), AcddError> {
    let mapping = parse_yaml_mapping(raw_yaml, context_label)?;
    let mut core_map = serde_yaml::Mapping::new();
    let mut extra = BTreeMap::new();
    for (k, v) in mapping {
        let Some(key_str) = k.as_str() else {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("{context_label} YAML keys must be strings"),
            ));
        };
        if core_keys.contains(&key_str) {
            core_map.insert(k, v);
        } else {
            let json_val = serde_json::to_value(&v).map_err(|err| {
                AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!("invalid value for '{key_str}' in {context_label}: {err}"),
                )
            })?;
            extra.insert(key_str.to_owned(), json_val);
        }
    }
    Ok((core_map, extra))
}

#[derive(Default, Deserialize)]
struct ContractProjectedFields {
    #[serde(default)]
    owners: Vec<String>,
    #[serde(default)]
    invariants: Vec<String>,
    #[serde(default)]
    acceptance_criteria: Vec<String>,
    #[serde(default)]
    guidance: Option<serde_yaml::Value>,
    #[serde(default)]
    required_skills: Vec<String>,
    #[serde(default)]
    repositories: Vec<RepoEntry>,
}

#[derive(Default, Deserialize)]
struct TaskProjectedFields {
    #[serde(default)]
    target: Option<String>,
    #[serde(default)]
    spec: Option<String>,
    #[serde(default)]
    scope: Vec<String>,
    #[serde(default)]
    extended_scope: Vec<ExtendedScopeEntry>,
    #[serde(default)]
    invariants: Vec<String>,
    #[serde(default)]
    acceptance_criteria: Vec<String>,
    #[serde(default = "default_contract_revision")]
    contract_revision: u32,
    #[serde(default)]
    subtasks: Vec<Subtask>,
}

fn deserialize_projected<T: serde::de::DeserializeOwned>(
    extra: &BTreeMap<String, Value>,
    context_label: &str,
) -> Result<T, AcddError> {
    let obj: serde_json::Map<String, Value> =
        extra.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    serde_json::from_value(Value::Object(obj)).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("invalid fields in {context_label}: {err}"),
        )
    })
}

fn normalize_task_extra_for_schema(extra: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let mut normalized = extra.clone();
    if let Some(Value::Array(subtasks)) = normalized.get_mut("subtasks") {
        for sub in subtasks {
            if let Some(obj) = sub
                .as_object_mut()
                .filter(|o| o.get("evidence").is_some_and(Value::is_null))
            {
                obj.remove("evidence");
            }
        }
    }
    normalized
}

/// Parse a Markdown + YAML frontmatter `SpecDocument` strictly under built-in `contract`/`memory` bases
/// (defaulting omitted `spec:` to built-in `contract`).
pub fn parse_spec(raw: &str) -> Result<SpecDocument, AcddError> {
    parse_spec_inner(raw, None, None, &BTreeMap::new(), true)
}

/// Parse a Markdown + YAML frontmatter `SpecDocument` strictly, validating non-core frontmatter and item
/// fields against `schema_override` (or the built-in `contract`/`memory` schema when `None`).
pub fn parse_spec_with_schema(
    raw: &str,
    schema_override: Option<&SpecSchemaDef>,
) -> Result<SpecDocument, AcddError> {
    parse_spec_inner(raw, schema_override, None, &BTreeMap::new(), true)
}

/// Parse a Markdown + YAML frontmatter `SpecDocument` against the active workspace `specs:` registry
/// and optional owning collection `(collection_key, SpecConfig)` in strict 3-step validation order.
pub fn parse_spec_with_collections(
    raw: &str,
    owning_col: Option<(&str, &SpecConfig)>,
    collections: &BTreeMap<String, SpecConfig>,
) -> Result<SpecDocument, AcddError> {
    parse_spec_inner(raw, None, owning_col, collections, true)
}

/// Parse a spec for roadmap/archive discovery so malformed `depends_on` entries can surface as graph warnings
/// while retaining strict validation on all direct spec parsing entrypoints.
pub(crate) fn parse_spec_for_roadmap(
    raw: &str,
    schema_override: Option<&SpecSchemaDef>,
    owning_col: Option<(&str, &SpecConfig)>,
    collections: &BTreeMap<String, SpecConfig>,
) -> Result<SpecDocument, AcddError> {
    parse_spec_inner(raw, schema_override, owning_col, collections, false)
}

struct ParsedStep1Item {
    item_token: String,
    heading_ref: TaskRef,
    core: TaskCoreYaml,
    extra: BTreeMap<String, Value>,
}

fn parse_step1_items(
    body: &str,
    strict_dep_syntax: bool,
) -> Result<Vec<ParsedStep1Item>, AcddError> {
    let blocks = locate_item_blocks(body)?;
    let mut seen_refs = BTreeSet::new();
    let mut parsed_items = Vec::with_capacity(blocks.len());

    for block in blocks {
        if !seen_refs.insert(block.heading_ref.clone()) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "duplicate item block '### {}: {}' (item ref must be unique across the spec)",
                    block.item_token, block.heading_ref
                ),
            ));
        }
        let block_label = format!("'### {}: {}'", block.item_token, block.heading_ref);
        let (item_core_map, item_extra) =
            split_yaml_mapping(block.yaml_slice, CORE_ITEM_FIELDS, &block_label)?;
        let item_core: TaskCoreYaml =
            serde_yaml::from_value(serde_yaml::Value::Mapping(item_core_map)).map_err(|err| {
                AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!("invalid YAML in {block_label}: {err}"),
                )
            })?;

        if let (Some(r), Some(tr)) = (&item_core.item_ref, &item_core.task_ref) {
            if r != tr {
                return Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "{} '{}' has conflicting 'ref' and 'task_ref'",
                        block.item_token, block.heading_ref
                    ),
                ));
            }
        }
        if let Some(yaml_ref) = item_core.task_ref.as_ref().or(item_core.item_ref.as_ref()) {
            if yaml_ref != &block.heading_ref {
                return Err(AcddError::new(
                    ErrorCode::SpecSchemaInvalid,
                    format!(
                        "item block heading '### {}: {}' disagrees with YAML ref '{yaml_ref}'",
                        block.item_token, block.heading_ref
                    ),
                ));
            }
        }
        if strict_dep_syntax {
            for dep in &item_core.depends_on {
                crate::deps::parse_dep_syntax(dep, &BTreeSet::new())?;
            }
        }

        parsed_items.push(ParsedStep1Item {
            item_token: block.item_token,
            heading_ref: block.heading_ref,
            core: item_core,
            extra: item_extra,
        });
    }

    Ok(parsed_items)
}

/// One schema-declared citation entry extracted from any item collection (including `tasks`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeclaredCitation {
    /// Collection key from the schema (`"tasks"`, `"memories"`, `"incidents"`, etc.).
    pub collection: String,
    /// Item reference within the specification document.
    pub item_ref: String,
    /// Declared citation field name.
    pub field: String,
    /// Trimmed citation text, or `Err(reason)` when the field or array member shape is invalid.
    pub value: Result<String, String>,
}

fn push_declared_field_citations(
    col_key: &str,
    item_ref: &str,
    field: &str,
    val: &Value,
    out: &mut Vec<DeclaredCitation>,
) {
    let push_one = |out: &mut Vec<DeclaredCitation>, value: Result<String, String>| {
        out.push(DeclaredCitation {
            collection: col_key.to_owned(),
            item_ref: item_ref.to_owned(),
            field: field.to_owned(),
            value,
        });
    };
    match val {
        Value::String(s) => push_one(out, Ok(s.trim().to_owned())),
        Value::Array(arr) => {
            for entry in arr {
                let value = entry.as_str().map_or_else(
                    || {
                        Err(format!(
                            "malformed citation entry in '{field}' (expected string)"
                        ))
                    },
                    |s| Ok(s.trim().to_owned()),
                );
                push_one(out, value);
            }
        }
        _ => push_one(
            out,
            Err(format!(
                "malformed citation field '{field}' (expected string or array of strings)"
            )),
        ),
    }
}

struct SpecParsePrelude<'a> {
    fm: SpecCoreFrontmatter,
    extra: BTreeMap<String, Value>,
    body: &'a str,
    parsed_items: Vec<ParsedStep1Item>,
    resolved_schema: SpecSchemaDef,
}

fn parse_spec_prelude<'a>(
    raw: &'a str,
    schema_override: Option<&SpecSchemaDef>,
    owning_col: Option<(&str, &SpecConfig)>,
    collections: &BTreeMap<String, SpecConfig>,
    strict_dep_syntax: bool,
) -> Result<SpecParsePrelude<'a>, AcddError> {
    // Step 1: Core parsing (frontmatter YAML, item blocks, item ref uniqueness).
    let (frontmatter_str, body) = split_frontmatter_required(raw)?;
    let (core_map, extra) =
        split_yaml_mapping(frontmatter_str, CORE_SPEC_FIELDS, "spec frontmatter")?;
    let fm: SpecCoreFrontmatter = serde_yaml::from_value(serde_yaml::Value::Mapping(core_map))
        .map_err(|err| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("invalid spec frontmatter YAML: {err}"),
            )
        })?;
    validate_core_frontmatter(&fm, strict_dep_syntax)?;
    let parsed_items = parse_step1_items(body, strict_dep_syntax)?;

    // Step 2: Active SchemaDef validation (frontmatter fields, declared item types, item fields).
    let resolved_schema = match schema_override {
        Some(schema) => schema.clone(),
        None if owning_col.is_none() && collections.is_empty() => match fm.spec.as_deref() {
            Some(sel) => builtin_spec_schema(sel)
                .unwrap_or_else(builtin_contract_schema)
                .clone(),
            None => builtin_contract_schema().clone(),
        },
        None => resolve_spec_schema(fm.spec.as_deref(), owning_col, collections)?,
    };
    resolved_schema
        .fields
        .validate_spec_fields(&extra, CORE_SPEC_FIELDS, "spec")?;
    Ok(SpecParsePrelude {
        fm,
        extra,
        body,
        parsed_items,
        resolved_schema,
    })
}

/// Extracts every schema-declared `citation_fields` value across all projected item collections
/// (including `tasks`), preserving malformed field/member shapes so callers fail closed.
pub fn extract_declared_citations(
    raw: &str,
    owning_col: Option<(&str, &SpecConfig)>,
    collections: &BTreeMap<String, SpecConfig>,
) -> Result<Vec<DeclaredCitation>, AcddError> {
    let prelude = parse_spec_prelude(raw, None, owning_col, collections, false)?;
    let token_to_col: BTreeMap<&str, (&str, &SpecItemSchemaDef)> = prelude
        .resolved_schema
        .items
        .iter()
        .map(|(col_key, def)| {
            let token = def.item.as_deref().unwrap_or(col_key.as_str());
            (token, (col_key.as_str(), def))
        })
        .collect();
    let mut out = Vec::new();
    for parsed in prelude.parsed_items {
        let Some(&(col_key, item_schema)) = token_to_col.get(parsed.item_token.as_str()) else {
            continue;
        };
        let item_ref = parsed.heading_ref.to_string();
        for field in &item_schema.citation_fields {
            if field == "depends_on" {
                for dep in &parsed.core.depends_on {
                    out.push(DeclaredCitation {
                        collection: col_key.to_owned(),
                        item_ref: item_ref.clone(),
                        field: field.clone(),
                        value: Ok(dep.trim().to_owned()),
                    });
                }
            } else if let Some(val) = parsed.extra.get(field) {
                push_declared_field_citations(col_key, &item_ref, field, val, &mut out);
            }
        }
    }
    Ok(out)
}

fn parse_spec_inner(
    raw: &str,
    schema_override: Option<&SpecSchemaDef>,
    owning_col: Option<(&str, &SpecConfig)>,
    collections: &BTreeMap<String, SpecConfig>,
    strict_dep_syntax: bool,
) -> Result<SpecDocument, AcddError> {
    let digest = acdd_core::format::hash::sha256_hex(raw.as_bytes());
    let SpecParsePrelude {
        fm,
        extra,
        body,
        parsed_items,
        resolved_schema,
    } = parse_spec_prelude(
        raw,
        schema_override,
        owning_col,
        collections,
        strict_dep_syntax,
    )?;

    let proj: ContractProjectedFields = deserialize_projected(&extra, "spec frontmatter")?;
    if proj
        .repositories
        .iter()
        .any(|r| r.name.trim().is_empty() || r.path.trim().is_empty())
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "spec repositories entries require non-empty 'name' and 'path'",
        ));
    }

    let spec_label = fm.spec.as_deref().unwrap_or(&resolved_schema.name);
    let (tasks, items) = project_parsed_items(parsed_items, &resolved_schema, spec_label)?;

    let doc_type = fm
        .doc_type
        .clone()
        .unwrap_or_else(|| fm.spec.clone().unwrap_or_else(|| "contract".to_owned()));

    Ok(SpecDocument {
        id: fm.id,
        title: fm.title,
        doc_type,
        workflow: fm.workflow,
        status: fm.status,
        cancellation_reason: fm.cancellation_reason,
        spec: fm.spec,
        goal: fm.goal,
        depends_on: fm.depends_on,
        owners: proj.owners,
        invariants: proj.invariants,
        acceptance_criteria: proj.acceptance_criteria,
        guidance: proj.guidance,
        required_skills: proj.required_skills,
        repositories: proj.repositories,
        linked_to: fm.linked_to,
        closure: fm.closure,
        spec_deltas: fm.spec_deltas,
        fields: extra,
        tasks,
        items,
        body: body.to_owned(),
        digest,
    })
}

fn validate_core_frontmatter(
    fm: &SpecCoreFrontmatter,
    strict_dep_syntax: bool,
) -> Result<(), AcddError> {
    if fm.id.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "spec frontmatter 'id' cannot be empty",
        ));
    }
    if !is_safe_path_segment_id(&fm.id) {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "spec frontmatter 'id' must be a single safe identifier without path separators or traversal, got '{}'",
                fm.id
            ),
        ));
    }
    if fm.title.trim().is_empty() {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "spec frontmatter 'title' cannot be empty",
        ));
    }
    if fm.status == SpecStatus::Cancelled
        && fm
            .cancellation_reason
            .as_deref()
            .is_none_or(|r| r.trim().is_empty())
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "cancelled spec requires non-empty 'cancellation_reason'",
        ));
    }
    if fm
        .closure
        .as_ref()
        .is_some_and(|c| c.status != SpecStatus::Completed)
    {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            "spec closure.status must be 'completed'",
        ));
    }
    validate_spec_deltas(&fm.spec_deltas)?;
    if strict_dep_syntax {
        for dep in &fm.depends_on {
            crate::deps::parse_dep_syntax(dep, &BTreeSet::new())?;
        }
    }
    Ok(())
}

type ProjectedSpecItems = (Vec<TaskSpec>, BTreeMap<String, Vec<SpecItem>>);

fn project_parsed_items(
    parsed_items: Vec<ParsedStep1Item>,
    resolved_schema: &SpecSchemaDef,
    spec_label: &str,
) -> Result<ProjectedSpecItems, AcddError> {
    let mut token_to_col: BTreeMap<&str, (&str, &SpecItemSchemaDef)> = BTreeMap::new();
    for (col_key, item_def) in &resolved_schema.items {
        let token = item_def.item.as_deref().unwrap_or(col_key.as_str());
        if token_to_col
            .insert(token, (col_key.as_str(), item_def))
            .is_some()
        {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "spec schema '{}' declares duplicate item token '{token}'",
                    resolved_schema.name
                ),
            ));
        }
    }

    let mut tasks = Vec::new();
    let mut items: BTreeMap<String, Vec<SpecItem>> = resolved_schema
        .items
        .keys()
        .filter(|col_key| col_key.as_str() != "tasks")
        .map(|col_key| (col_key.clone(), Vec::new()))
        .collect();

    for mut parsed in parsed_items {
        let Some(&(col_key, item_schema)) = token_to_col.get(parsed.item_token.as_str()) else {
            let mut err = AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "spec type '{spec_label}' does not declare item type '{}'",
                    parsed.item_token
                ),
            )
            .with_diag_code(DIAG_SPEC_ITEM_UNKNOWN);
            if let Some(suggestion) =
                suggest_similar_key(&parsed.item_token, token_to_col.keys().copied())
            {
                err = err.with_hint(format!("did you mean '{suggestion}'?"));
            }
            return Err(err);
        };

        let normalized = normalize_task_extra_for_schema(&parsed.extra);
        item_schema.fields.validate_spec_fields(
            &normalized,
            CORE_ITEM_FIELDS,
            &format!("{} '{}'", parsed.item_token, parsed.heading_ref),
        )?;

        let tags = parsed.core.take_tags_or_default();

        if col_key == "tasks" {
            tasks.push(build_task_spec_from_parsed(parsed, tags)?);
        } else {
            items.entry(col_key.to_owned()).or_default().push(SpecItem {
                item: parsed.item_token,
                item_ref: parsed.heading_ref,
                depends_on: parsed.core.depends_on,
                tags,
                status: parsed.core.status,
                receipt: parsed.core.receipt,
                fields: parsed.extra,
            });
        }
    }
    Ok((tasks, items))
}

fn build_task_spec_from_parsed(
    parsed: ParsedStep1Item,
    tags: Vec<String>,
) -> Result<TaskSpec, AcddError> {
    let block_label = format!("'### {}: {}'", parsed.item_token, parsed.heading_ref);
    let tp: TaskProjectedFields = deserialize_projected(&parsed.extra, &block_label)?;
    if tp.contract_revision < 1 {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "task '{}' contract_revision must be >= 1",
                parsed.heading_ref
            ),
        ));
    }
    let mut seen_subtasks = BTreeSet::new();
    for sub in &tp.subtasks {
        if !seen_subtasks.insert(sub.subtask_ref.clone()) {
            return Err(AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!(
                    "duplicate subtask_ref '{}' in task '{}'",
                    sub.subtask_ref, parsed.heading_ref
                ),
            ));
        }
        sub.validate(&parsed.heading_ref)?;
    }
    Ok(TaskSpec {
        task_ref: parsed.heading_ref,
        target: tp.target,
        spec: tp.spec,
        scope: tp.scope,
        extended_scope: tp.extended_scope,
        depends_on: parsed.core.depends_on,
        tags,
        invariants: tp.invariants,
        acceptance_criteria: tp.acceptance_criteria,
        contract_revision: tp.contract_revision,
        status: parsed.core.status,
        subtasks: tp.subtasks,
        receipt: parsed.core.receipt,
    })
}

pub(super) struct LocatedItemBlock<'a> {
    pub(super) item_token: String,
    pub(super) heading_ref: TaskRef,
    pub(super) yaml_slice: &'a str,
    pub(super) yaml_byte_start: usize,
    pub(super) yaml_byte_end: usize,
}

fn is_valid_item_token(token: &str) -> bool {
    !token.is_empty()
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_yaml_info(info: &str) -> bool {
    matches!(info, "yaml" | "yml")
}

fn section_contains_yaml_fence(lines: &[(usize, &str)], idx: usize) -> bool {
    let mut fences = FenceTracker::default();
    for (_, line) in &lines[idx..] {
        match fences.step(line) {
            FenceLine::Open(info) if is_yaml_info(info) => return true,
            FenceLine::Text if matches!(parse_atx_heading(line), Some((2..=4, _))) => return false,
            _ => {}
        }
    }
    false
}

fn parse_item_heading_candidate<'a>(
    line: &'a str,
    lines: &'a [(usize, &'a str)],
    next_idx: usize,
) -> Option<(&'static str, &'a str, &'a str)> {
    let (3, rest) = parse_atx_heading(line)? else {
        return None;
    };
    let (raw_token, raw_ref) = rest.split_once(':')?;
    let token = raw_token.trim();
    if !is_valid_item_token(token) {
        return None;
    }
    let ref_str = raw_ref.trim();
    if token == "task" {
        return Some(("task", token, ref_str));
    }
    if ref_str.is_empty() || ref_str.starts_with("//") || ref_str.chars().any(char::is_whitespace) {
        return None;
    }
    if section_contains_yaml_fence(lines, next_idx) {
        return Some(("item", token, ref_str));
    }
    None
}

fn scan_item_yaml_block(
    lines: &[(usize, &str)],
    idx: &mut usize,
    item_token: &str,
    item_ref: &TaskRef,
) -> Result<Option<(usize, usize)>, AcddError> {
    let mut found_yaml: Option<(usize, usize)> = None;
    let mut fence_open_byte: Option<usize> = None;
    let mut fences = FenceTracker::default();

    while *idx < lines.len() {
        let (sub_start, sub_line) = lines[*idx];
        match fences.step(sub_line) {
            FenceLine::Text if matches!(parse_atx_heading(sub_line), Some((2..=4, _))) => break,
            FenceLine::Open(info) if fence_open_byte.is_none() && is_yaml_info(info) => {
                fence_open_byte = Some(sub_start + sub_line.len());
            }
            FenceLine::Close if fence_open_byte.is_some() => {
                found_yaml = fence_open_byte.map(|start| (start, sub_start));
                *idx += 1;
                break;
            }
            _ => {}
        }
        *idx += 1;
    }

    if fence_open_byte.is_some() && found_yaml.is_none() {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("unclosed ```yaml block under '### {item_token}: {item_ref}'"),
        ));
    }
    if found_yaml.is_none() && item_token == "task" {
        return Err(AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("task '### task: {item_ref}' is missing fenced ```yaml block"),
        ));
    }
    Ok(found_yaml)
}

pub(super) fn locate_item_blocks(body: &str) -> Result<Vec<LocatedItemBlock<'_>>, AcddError> {
    let mut blocks = Vec::new();
    let mut fences = FenceTracker::default();

    let lines: Vec<(usize, &str)> = body
        .split_inclusive('\n')
        .scan(0usize, |acc, line| {
            let start = *acc;
            *acc += line.len();
            Some((start, line))
        })
        .collect();

    let mut idx = 0usize;
    while idx < lines.len() {
        let (_, line) = lines[idx];
        if fences.step(line) != FenceLine::Text {
            idx += 1;
            continue;
        }
        let Some((kind_label, token, ref_str)) =
            parse_item_heading_candidate(line, &lines, idx + 1)
        else {
            idx += 1;
            continue;
        };
        let item_ref = TaskRef::new(ref_str).map_err(|err| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("invalid {kind_label} heading '### {token}: {ref_str}': {err}"),
            )
        })?;
        idx += 1;
        let yaml_range = scan_item_yaml_block(&lines, &mut idx, token, &item_ref)?;
        let (yaml_slice, yaml_byte_start, yaml_byte_end) = match yaml_range {
            Some((s, e)) => (&body[s..e], s, e),
            None => ("{}", 0, 0),
        };
        blocks.push(LocatedItemBlock {
            item_token: token.to_owned(),
            heading_ref: item_ref,
            yaml_slice,
            yaml_byte_start,
            yaml_byte_end,
        });
    }

    Ok(blocks)
}
