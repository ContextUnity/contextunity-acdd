use super::coordination;
use super::core::{
    is_freshness_envelope, ordered_fields, render_field, render_markdown, render_markdown_fields,
    shorten_hash,
};
use super::core::{OperationKind, OutputFormat};
use super::discovery::{self, DiscoveryKind};
use super::fields::text_field;
use super::lint;
use super::text::append_fenced_block;
use super::traversal;
use acdd_core::subsystems::{PresentationKey, ToolId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct CompactRootDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_preview: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    freshness: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relations: Option<Vec<String>>,
    #[serde(flatten)]
    fields: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct NavigationItemDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kind: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    qualname: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    is_test: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generated: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct NavigationPageDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grouped_by_file: Option<BTreeMap<String, Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    has_more: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_offset: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    continuation_hint: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    computation_truncated: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byte_limited: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

impl NavigationPageDto {
    fn is_paging_envelope(&self) -> bool {
        self.offset.is_some()
            && self.limit.is_some()
            && self.generation.as_ref().is_some_and(Value::is_string)
    }

    fn has_continuation(&self) -> bool {
        self.has_more == Some(Value::Bool(true))
            || self.next_offset.as_ref().is_some_and(|o| !o.is_null())
    }

    fn page_limited(&self) -> bool {
        matches!(self.computation_truncated, Some(Value::Bool(true)))
            || matches!(self.byte_limited, Some(Value::Bool(true)))
    }

    fn empty_page(&self) -> bool {
        !self.page_limited()
            && self.has_more != Some(Value::Bool(true))
            && (self.total.as_ref().is_some_and(|t| t == 0)
                || self.items.as_ref().is_some_and(Vec::is_empty))
    }
}

#[derive(Deserialize, Serialize)]
struct FreshnessDto {
    status: String,
    refresh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_root: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corpus_hash: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checked_at_unix_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files_checked: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inventory_scan_ms: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

/// Formats one resolved semantic value for the requested surface.
pub(crate) fn render(value: &Value, format: OutputFormat, title: &str) -> String {
    if format == OutputFormat::Json {
        return serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned());
    }
    use {PresentationKey as K, ToolId as T};
    match PresentationKey::parse(title) {
        Some(K::Tool(T::CodeMapOverview)) => {
            discovery::render(value, title, DiscoveryKind::Overview)
        }
        Some(K::Tool(T::CodeMapInspect)) => discovery::render(value, title, DiscoveryKind::Inspect),
        Some(K::Tool(T::AcddSearch) | K::Search) => {
            discovery::render(value, title, DiscoveryKind::Search)
        }
        Some(K::Tool(T::AstGrepSearch)) => discovery::render(value, title, DiscoveryKind::Ast),
        Some(K::Tool(T::CodeMapLint)) => lint::render(value, title),
        Some(K::Tool(T::GetDoc) | K::SearchDocs) => coordination::render_docs(value, title),
        Some(K::Tool(T::AcddRead)) => render_acdd_read(value),
        _ => render_markdown(value, title),
    }
}

/// Formats a discovery result using its semantic operation identity.
pub(super) fn render_presented(
    value: &Value,
    format: OutputFormat,
    title: &str,
    discovery: Option<DiscoveryKind>,
) -> String {
    match (format, discovery) {
        (OutputFormat::Markdown, Some(kind)) => discovery::render(value, title, kind),
        _ => render(value, format, title),
    }
}

/// Renders one operation with an admitted domain layout when its semantic operation is known.
pub fn render_for_operation(
    value: &Value,
    format: OutputFormat,
    title: &str,
    discovery: Option<DiscoveryKind>,
    operation: OperationKind,
) -> String {
    if format == OutputFormat::Markdown
        && operation == OperationKind::Navigation
        && discovery.is_none()
    {
        if let Some(rendered) = super::analyze::render_if_analyze(value, title) {
            return rendered;
        }
        if let Some(kind) = traversal::kind_for(title, value) {
            return traversal::render_traversal(value, title, kind);
        }
    }
    render_presented(value, format, title, discovery)
}

/// Applies only presentation compaction permitted for a known operation.
pub fn compact(value: &mut Value, operation: OperationKind, explain: Option<bool>) {
    if operation != OperationKind::Navigation {
        return;
    }
    shorten_metadata_hashes(value);
    if !value.is_object() {
        return;
    }
    let Ok(mut root) = serde_json::from_value::<CompactRootDto>(value.clone()) else {
        return;
    };
    if let Some(explain) = explain {
        compact_symbol(&mut root, explain);
    }
    let source_cont = root
        .source_preview
        .as_ref()
        .and_then(Value::as_object)
        .is_some_and(|p| {
            p.get("has_more") == Some(&Value::Bool(true))
                || p.get("next_source_offset")
                    .and_then(Value::as_u64)
                    .is_some_and(|o| o > 0)
        });
    let (mut nested_cont, mut saw_page, mut all_empty) = (false, false, true);
    for key in KNOWN_PAGE_FIELDS {
        let Some(page_val) = root.fields.get_mut(*key) else {
            continue;
        };
        if !page_val.is_object() {
            continue;
        }
        let Ok(mut page) = serde_json::from_value::<NavigationPageDto>(page_val.clone()) else {
            continue;
        };
        if page.is_paging_envelope() {
            saw_page = true;
            all_empty &= page.empty_page();
            nested_cont |= page.has_continuation();
        }
        compact_navigation_page(&mut page);
        if let Ok(encoded) = serde_json::to_value(page) {
            *page_val = encoded;
        }
    }
    if !source_cont && !nested_cont && !has_root_continuation(&root.fields) {
        root.generation = None;
    } else if let Some(Value::String(gen)) = &mut root.generation {
        if is_hex_hash(gen) {
            *gen = shorten_hash(gen).to_owned();
        }
    }
    compact_freshness(&mut root.freshness);
    if saw_page
        && all_empty
        && !source_cont
        && root.freshness.as_ref().is_some_and(is_noop_freshness)
    {
        root.freshness = None;
    }
    if let Ok(encoded) = serde_json::to_value(root) {
        *value = encoded;
    }
}

pub(super) fn is_hex_hash(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn is_noop_freshness(v: &Value) -> bool {
    v.as_object().is_some_and(|f| {
        matches!(
            f.get("status").and_then(Value::as_str),
            Some("matched" | "source_inventory_matched")
        ) && f.get("refresh").and_then(Value::as_str) == Some("none")
    })
}

fn render_acdd_read(value: &Value) -> String {
    let Some(obj) = value.as_object() else {
        let mut out = String::from("# acdd_read\n");
        render_markdown_fields(&mut out, value, 0, &[]);
        return out;
    };
    let mut out = if let Some(header) = text_field(value, "header") {
        format!("# acdd_read — {}\n", super::text::escape_text(header))
    } else if let Some(path) =
        text_field(value, "path").or_else(|| obj.get("node").and_then(|n| text_field(n, "path")))
    {
        let mode = text_field(value, "mode")
            .map(|m| format!(" (`{m}`)"))
            .unwrap_or_default();
        format!("# acdd_read — `{path}`{mode}\n")
    } else {
        String::from("# acdd_read\n")
    };
    let meta = read_meta(value, obj);
    if !meta.is_empty() {
        out.push_str(&format!("{}\n", meta.join(" | ")));
    }
    const CONSUMED: &[&str] = &[
        "mode",
        "path",
        "header",
        "in_write_scope",
        "content_digest",
        "graph_pulse",
        "truncated",
        "next_start_line",
        "next_path_index",
        "source_preview",
        "node",
        "generation",
        "content",
        "source",
        "footer",
    ];
    for (k, child) in ordered_fields(obj) {
        if CONSUMED.contains(&k) {
            continue;
        }
        // `pre_edit_shield` already lists the source-scoped rules; keep the remaining governance facts.
        let filtered;
        let child = match child {
            Value::Object(gov) if k == "governance" => {
                let mut gov = gov.clone();
                gov.remove("arch_rules");
                filtered = Value::Object(gov);
                &filtered
            }
            _ => child,
        };
        render_field(&mut out, k, child, 0);
    }
    let lang = infer_read_language(obj);
    for k in ["content", "source"] {
        if let Some(code) = obj.get(k).and_then(Value::as_str) {
            append_fenced_block(&mut out, lang, code, 0);
        }
    }
    if let Some(footer) = text_field(value, "footer") {
        out.push_str(&format!("{footer}\n"));
    }
    out
}

/// One-line read metadata: write scope, digest, graph pulse counts, paging cursors, and source preview facts.
fn read_meta(value: &Value, obj: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut meta = Vec::new();
    if let Some(scope) = text_field(value, "in_write_scope") {
        meta.push(format!("scope=`{scope}`"));
    }
    if let Some(digest) = text_field(value, "content_digest") {
        meta.push(format!("digest=`{}`", shorten_hash(digest)));
    }
    if let Some(pulse) = obj.get("graph_pulse").and_then(Value::as_object) {
        let parts: Vec<String> = ["callers", "edges", "invariants"]
            .into_iter()
            .filter_map(|k| {
                pulse
                    .get(k)
                    .and_then(Value::as_u64)
                    .filter(|&n| n > 0)
                    .map(|n| format!("{n} {k}"))
            })
            .collect();
        if !parts.is_empty() {
            meta.push(format!("pulse={}", parts.join(", ")));
        }
    }
    if obj.get("truncated") == Some(&Value::Bool(true)) {
        meta.push("truncated=true".to_owned());
    }
    if let Some(next_start) = obj.get("next_start_line").and_then(Value::as_u64) {
        meta.push(format!("next_start_line={next_start}"));
    }
    if let Some(next_path) = obj.get("next_path_index").and_then(Value::as_u64) {
        meta.push(format!("next_path_index={next_path}"));
    }
    if let Some(p) = obj.get("source_preview").and_then(Value::as_object) {
        push_source_preview_meta(value, p, &mut meta);
    }
    meta
}

fn push_source_preview_meta(
    value: &Value,
    p: &serde_json::Map<String, Value>,
    meta: &mut Vec<String>,
) {
    if let (Some(s), Some(e)) = (
        p.get("start_line").and_then(Value::as_u64),
        p.get("end_line").and_then(Value::as_u64),
    ) {
        meta.push(format!("lines={s}-{e}"));
    }
    if let Some(bo) = p
        .get("body_offset")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
    {
        meta.push(format!("**body_offset**: `{bo}`"));
    }
    if p.get("has_more") == Some(&Value::Bool(true)) {
        let bl = p.get("body_lines").and_then(Value::as_u64).unwrap_or(0);
        let tbl = p
            .get("total_body_lines")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let next = p
            .get("next_source_offset")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let gen = text_field(value, "generation")
            .map(|g| if is_hex_hash(g) { shorten_hash(g) } else { g })
            .unwrap_or("unavailable");
        meta.push(format!("**body_lines**: `{bl}` | **total_body_lines**: `{tbl}` | **next_source_offset**: `{next}` | **generation**: `\"{gen}\"`"));
    }
}

fn infer_read_language(object: &Map<String, Value>) -> &str {
    if object.get("mode").and_then(Value::as_str) == Some("delta") {
        return "diff";
    }
    if let Some(lang) = object.get("node").and_then(|n| text_field(n, "language")) {
        return lang;
    }
    let path = object
        .get("path")
        .and_then(Value::as_str)
        .or_else(|| object.get("node").and_then(|n| text_field(n, "path")))
        .unwrap_or("");
    if object.get("mode").and_then(Value::as_str) == Some("search")
        && path.contains(['*', '?', '['])
    {
        return "text";
    }
    match path
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("rs") => "rust",
        Some("py") => "python",
        Some("ts" | "tsx") => "typescript",
        Some("js" | "jsx" | "mjs" | "cjs") => "javascript",
        Some("md" | "markdown") => "markdown",
        Some("yaml" | "yml") => "yaml",
        Some("json") => "json",
        Some("toml") => "toml",
        Some("sh" | "bash") => "bash",
        Some("sql") => "sql",
        _ => "text",
    }
}

fn has_root_continuation(fields: &BTreeMap<String, Value>) -> bool {
    fields.get("has_more") == Some(&Value::Bool(true))
        || fields.get("next_offset").is_some_and(|o| !o.is_null())
}

fn compact_navigation_page(page: &mut NavigationPageDto) {
    if let Some(items) = &mut page.items {
        for item in items {
            compact_navigation_item(item);
        }
    }
    if let Some(groups) = &mut page.grouped_by_file {
        for g in groups.values_mut().filter_map(Value::as_array_mut) {
            for item in g {
                compact_navigation_item(item);
            }
        }
    }
    if page.is_paging_envelope() {
        compact_paging_metadata(page);
    }
}

fn compact_paging_metadata(page: &mut NavigationPageDto) {
    if page.has_continuation() {
        if let Some(Value::String(gen)) = &mut page.generation {
            if is_hex_hash(gen) {
                let short = shorten_hash(gen).to_owned();
                if let Some(Value::String(hint)) = &mut page.continuation_hint {
                    *hint = hint.replace(gen.as_str(), &short);
                }
                *gen = short;
            }
        }
        return;
    }
    if page.page_limited() {
        if let Some(Value::String(gen)) = &mut page.generation {
            *gen = shorten_hash(gen).to_owned();
        }
        return;
    }
    if page.empty_page() {
        page.offset = None;
        page.limit = None;
        page.has_more = None;
        page.generation = None;
        page.next_offset = None;
        page.continuation_hint = None;
        return;
    }
    page.generation = None;
    page.continuation_hint = None;
    if page.has_more == Some(Value::Bool(false)) {
        page.next_offset = None;
    }
}

fn compact_navigation_item(value: &mut Value) {
    if !value.is_object() {
        return;
    }
    let Ok(mut item) = serde_json::from_value::<NavigationItemDto>(value.clone()) else {
        return;
    };
    if ![&item.id, &item.kind, &item.name, &item.path]
        .iter()
        .all(|v| v.as_ref().is_some_and(Value::is_string))
    {
        return;
    }
    for flag in [&mut item.is_test, &mut item.generated] {
        if let Some(v) = flag {
            if *v == false || *v == 0 {
                *flag = None;
            } else if *v == true || v.as_i64().is_some_and(|n| n != 0) {
                *v = Value::Bool(true);
            }
        }
    }
    if item.qualname.is_some() && item.qualname == item.name {
        item.qualname = None;
    }
    if let Ok(encoded) = serde_json::to_value(item) {
        *value = encoded;
    }
}

fn compact_symbol(root: &mut CompactRootDto, explain: bool) {
    for key in ["documents", "coverage"] {
        if matches!(root.fields.get(key), Some(v) if is_empty_collection(v)) {
            root.fields.remove(key);
        }
    }
    if explain {
        const RELATIONS: &[&str] = &[
            "calls",
            "callers",
            "implements",
            "implementors",
            "overrides",
            "dependencies",
            "unwired",
            "incoming",
            "outgoing",
        ];
        for key in RELATIONS {
            if matches!(root.fields.get(*key), Some(v) if is_empty_collection(v)) {
                root.fields.remove(*key);
            }
        }
        let present: Vec<String> = RELATIONS
            .iter()
            .copied()
            .filter(|k| root.fields.contains_key(*k))
            .map(str::to_owned)
            .collect();
        root.relations = Some(present);
    }
}

fn is_empty_collection(value: &Value) -> bool {
    value.as_array().is_some_and(Vec::is_empty)
        || value.get("total").is_some_and(|t| t == 0)
        || (value.get("total").is_none()
            && value
                .get("items")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty))
        || value
            .get("items")
            .and_then(Value::as_object)
            .is_some_and(Map::is_empty)
}

fn compact_freshness(freshness: &mut Option<Value>) {
    let Some(value) = freshness else {
        return;
    };
    if !value
        .as_object()
        .is_some_and(|f| is_freshness_envelope(f, false))
    {
        return;
    }
    let Ok(mut dto) = serde_json::from_value::<FreshnessDto>(value.clone()) else {
        return;
    };
    dto.checked_at_unix_ms = None;
    dto.inventory_scan_ms = None;
    if matches!(dto.status.as_str(), "matched" | "source_inventory_matched")
        && dto.refresh == "none"
    {
        dto.output_root = None;
        dto.corpus_hash = None;
        dto.generation = None;
        dto.status = "matched".to_owned();
    }
    if let Ok(encoded) = serde_json::to_value(dto) {
        *value = encoded;
    }
}

#[derive(Deserialize, Serialize)]
struct HashEnvelopeDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    metadata: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    freshness: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct HashMetadataDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    output_root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    corpus_hash: Option<String>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

fn shorten_hash_dto(val: &mut Value) -> bool {
    let Ok(mut dto) = serde_json::from_value::<HashMetadataDto>(val.clone()) else {
        return false;
    };
    dto.output_root = dto.output_root.map(|h| shorten_hash(&h).to_owned());
    dto.corpus_hash = dto.corpus_hash.map(|h| shorten_hash(&h).to_owned());
    let Ok(encoded) = serde_json::to_value(dto) else {
        return false;
    };
    *val = encoded;
    true
}

/// Applies the legacy hash shortening helper only to explicit presentation metadata.
pub(crate) fn shorten_metadata_hashes(value: &mut Value) {
    let Ok(mut envelope) = serde_json::from_value::<HashEnvelopeDto>(value.clone()) else {
        return;
    };
    let mut changed = false;
    if let Some(meta_val) = &mut envelope.metadata {
        if matches!(meta_val.as_object(), Some(m) if is_tool_metadata(m)) {
            changed |= shorten_hash_dto(meta_val);
        }
    }
    if let Some(fresh_val) = &mut envelope.freshness {
        if matches!(fresh_val.as_object(), Some(f) if is_freshness_envelope(f, false)) {
            changed |= shorten_hash_dto(fresh_val);
        }
    }
    if changed {
        if let Ok(encoded) = serde_json::to_value(envelope) {
            *value = encoded;
        }
    }
}

pub(super) const KNOWN_PAGE_FIELDS: &[&str] = &[
    "components",
    "languages",
    "coverage_by_workspace",
    "nodes",
    "items",
    "matches",
    "documented_in",
    "governing_invariants",
    "analysis_gaps",
    "incoming",
    "outgoing",
    "calls",
    "callers",
    "implements",
    "implementors",
    "overrides",
    "dependencies",
    "unwired",
    "untested_public_surface",
    "doc_diagnostics",
    "referenced_symbol_candidates",
    "phantom_tested",
    "dead_tails",
    "dangling_calls",
    "hotspots",
    "inbound_callers",
    "outbound_dependencies",
    "internal_only_public",
    "roots",
    "changed_symbols",
    "uncovered_symbols",
    "affected_docs",
    "unmapped_changes",
    "tests",
    "pairs",
    "files",
];

pub(super) fn is_tool_metadata(object: &Map<String, Value>) -> bool {
    object.get("generation").is_some_and(Value::is_string)
        && object.iter().all(|(k, v)| match k.as_str() {
            "generation" | "status" | "refresh" | "output_root" | "corpus_hash" => v.is_string(),
            "files_checked" => v.as_u64().is_some(),
            _ => false,
        })
}
