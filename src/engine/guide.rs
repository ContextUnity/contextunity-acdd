//! Built-in CLI and MCP guidance topics; `init` delegates to [`super::init`].

use super::init;
use acdd_core::config::{load_adapter, Adapter, ACDD_CONFIG_FILE};
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::fs::canonicalize_path;
use acdd_core::fs::walk::{nested_files_ignoring, WalkOptions};
use acdd_core::ports::code_client::{
    CodeLintOp, CodeProviderClient, CodeRequest, CodeResponse, LintCategoryWire, LintRuleView,
};
use acdd_core::subsystems::{SubsystemId, ToolId};
use anyhow::{bail, Result};
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

const TOPICS: &[(&str, Option<SubsystemId>)] = &[
    ("query", None),
    ("init", None),
    ("adapter", None),
    ("validate", None),
    ("code", Some(SubsystemId::Code)),
    ("ast", Some(SubsystemId::Code)),
    ("lint", Some(SubsystemId::Lint)),
    ("docs", Some(SubsystemId::Docs)),
    ("lifecycle", Some(SubsystemId::State)),
    ("acdd", Some(SubsystemId::State)),
    ("gates", Some(SubsystemId::State)),
    ("subtasks", Some(SubsystemId::State)),
];

#[derive(Debug, Clone, Serialize)]
struct McpCallExample<A> {
    name: &'static str,
    arguments: A,
}

#[derive(Debug, Clone, Serialize)]
struct McpCliExample<A> {
    mcp: McpCallExample<A>,
    cli: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct CliExample {
    cli: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct EmptyArgs {}

#[derive(Debug, Clone, Serialize)]
struct ActionArg {
    action: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct NodeActionArgs {
    action: &'static str,
    node: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct VerifyArgs {
    node: &'static str,
    test_target: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct DocsSearchArgs {
    pattern: &'static str,
    scope: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct LifecycleRecoveryGuide {
    #[serde(rename = "TASK_ALREADY_CLAIMED")]
    task_already_claimed: &'static str,
    #[serde(rename = "STALE_CLAIM_REVISION")]
    stale_claim_revision: &'static str,
    #[serde(rename = "TASK_PROOF_UNOBSERVED")]
    task_proof_unobserved: &'static str,
    #[serde(rename = "TASK_CANDIDATE_MISMATCH")]
    task_candidate_mismatch: &'static str,
    #[serde(rename = "TASK_NOT_INTEGRATED")]
    task_not_integrated: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct LifecycleGuide<E> {
    purpose: &'static str,
    authority: &'static str,
    steps: Vec<&'static str>,
    runners: &'static str,
    blackboard: &'static str,
    recovery: LifecycleRecoveryGuide,
    example: E,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct GatesGuide<E> {
    purpose: &'static str,
    steps: Vec<&'static str>,
    when: &'static str,
    transitions: &'static str,
    persistence: &'static str,
    verification: &'static str,
    example: E,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct SubtasksDeliveryGuide {
    terminal_statuses: Vec<&'static str>,
    evidence_required_for: Vec<&'static str>,
    evidence_boundary: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct SubtasksGuide<E> {
    purpose: &'static str,
    steps: Vec<&'static str>,
    delivery: SubtasksDeliveryGuide,
    example: E,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct QueryGuide {
    start: &'static str,
    sql_schema: &'static str,
    symbols: &'static str,
    snippets: &'static str,
    tests: &'static str,
    queries: String,
    diagnostics: String,
    documents: &'static str,
    pages: &'static str,
    recovery: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct CodeGuide {
    purpose: &'static str,
    steps: Vec<String>,
    example: McpCliExample<EmptyArgs>,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct CodeCliCommands {
    read_selector: &'static str,
    read_modes: &'static str,
    overview: &'static str,
    search: &'static str,
    inspect: &'static str,
    impact: &'static str,
    explain: &'static str,
    analyze: String,
    query_run: &'static str,
    ast_grep: &'static str,
    lint: String,
    docs: &'static str,
    worktree_exec: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct CodeCliGuide {
    purpose: &'static str,
    commands: CodeCliCommands,
    steps: Vec<&'static str>,
    note: &'static str,
    example: CliExample,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct AdapterGuide {
    filename: &'static str,
    template: &'static str,
    keys: Vec<&'static str>,
    preset: &'static str,
    specs: &'static str,
    modules: &'static str,
    linked_workspaces: &'static str,
    default: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct DocsGuide<E> {
    frontmatter: &'static str,
    invariant: &'static str,
    types: Vec<&'static str>,
    purpose: &'static str,
    steps: Vec<&'static str>,
    example: E,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct BlackboardTopicsGuide {
    draft: &'static str,
    notes: &'static str,
    findings: &'static str,
    blockers: &'static str,
    decisions: &'static str,
    deferred: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AcddPresetsGuide {
    full: &'static str,
    index: &'static str,
    spec: &'static str,
    state: &'static str,
    minimal: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AcddMcpToolsGuide {
    code: Vec<&'static str>,
    lint: Vec<&'static str>,
    docs: Vec<&'static str>,
    core: Vec<&'static str>,
    state: Vec<&'static str>,
    plugins: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AcddGuide {
    purpose: &'static str,
    steps: Vec<&'static str>,
    presets: AcddPresetsGuide,
    mcp_tools: AcddMcpToolsGuide,
    example: McpCliExample<ActionArg>,
    references: Vec<&'static str>,
    blackboard_topics: BlackboardTopicsGuide,
    review_contours: Vec<&'static str>,
    commit_authority: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AcddCliCommandsGuide {
    code: Vec<&'static str>,
    docs: Vec<&'static str>,
    spec: Vec<&'static str>,
    core: Vec<&'static str>,
    state: Vec<&'static str>,
    plugins: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AcddCliGuide {
    purpose: &'static str,
    steps: Vec<&'static str>,
    cli_commands: AcddCliCommandsGuide,
    example: CliExample,
    references: Vec<&'static str>,
    blackboard_topics: BlackboardTopicsGuide,
    review_contours: Vec<&'static str>,
    commit_authority: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AstCapabilitiesGuide {
    complete_syntax: &'static str,
    declaration_without_body: &'static str,
    fragment_probe: &'static str,
    attribute: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AstProfileMatrixGuide {
    rust: Vec<&'static str>,
    python: Vec<&'static str>,
    typescript_javascript: Vec<&'static str>,
    html_vue: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct AstWildcardsGuide {
    #[serde(rename = "$NAME")]
    single: &'static str,
    #[serde(rename = "$$$SEQ")]
    seq: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AstGuide {
    capabilities: AstCapabilitiesGuide,
    profile_matrix: AstProfileMatrixGuide,
    wildcards: AstWildcardsGuide,
    examples: Vec<&'static str>,
    diagnostics: &'static str,
}

#[derive(Debug, Clone, Serialize)]
struct AstCliGuide {
    #[serde(flatten)]
    base: AstGuide,
    purpose: &'static str,
    steps: Vec<&'static str>,
    cli: &'static str,
    example: CliExample,
    references: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
struct ValidateGuide {
    valid: bool,
    root: PathBuf,
    roots: Vec<PathBuf>,
    files: usize,
    bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
struct LintCatalogGuide {
    mode: &'static str,
    total: usize,
    repository_count: usize,
    embedded_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    disabled_rules: Vec<acdd_core::ports::code_client::DisabledRuleView>,
    rules: Vec<LintRuleView>,
}

/// Produce guide content using the invocation's selected configuration.
pub fn run(root: &Path, topic: &str, force: bool) -> Result<Value> {
    let root = canonicalize_path(root)?;
    if topic.trim() == "init" {
        return init::initialize(&root, force);
    }
    let explicit_config = std::env::var_os("ACDD_CONFIG").map(PathBuf::from);
    let adapter = load_adapter(&root, explicit_config.as_deref())?;
    run_with_adapter(&root, topic, force, &adapter, None)
}

/// Produce the same guide from an already resolved CLI or MCP adapter; the `lint` topic queries
/// rules from the supplied external `acdd-code` provider when present.
pub(crate) fn run_with_adapter(
    root: &Path,
    topic: &str,
    force: bool,
    adapter: &Adapter,
    provider: Option<&dyn CodeProviderClient>,
) -> Result<Value> {
    run_with_adapter_mode(root, topic, force, false, adapter, provider)
}

/// Produce guide content using an already resolved adapter, optionally formatted for CLI-only callers (`cli_only`).
pub(crate) fn run_with_adapter_mode(
    root: &Path,
    topic: &str,
    force: bool,
    cli_only: bool,
    adapter: &Adapter,
    provider: Option<&dyn CodeProviderClient>,
) -> Result<Value> {
    let root = canonicalize_path(root)?;
    let topic = topic.trim();
    let topic = if topic.is_empty() { "query" } else { topic };
    if topic == "init" {
        return init::initialize(&root, force);
    }
    let enabled = |module: Option<SubsystemId>| {
        module.is_none_or(|m| adapter.modules.is_subsystem_enabled(m))
    };
    if TOPICS
        .iter()
        .any(|(name, module)| *name == topic && !enabled(*module))
    {
        return Ok(Value::Object(Map::new()));
    }
    let mut value = if topic == "lint" {
        lint_catalog(provider)
    } else if cli_only {
        topic_value_cli(&root, topic, adapter)?
    } else {
        topic_value(&root, topic, adapter)?
    };
    if let Some(fields) = value.as_object_mut() {
        filter_guide_fields_for_modules(topic, adapter, fields);
    }
    Ok(value)
}

/// Rule catalog of the `lint` topic queried from the supplied external `acdd-code` provider.
fn lint_catalog(provider: Option<&dyn CodeProviderClient>) -> Value {
    let Some(provider) = provider else {
        return Value::Object(Map::new());
    };
    let request = CodeRequest::LintDetail {
        lint_op: CodeLintOp::Rules,
        categories: vec![],
        path: None,
        rule_id: None,
        allow_path: None,
        rule_ids: vec![],
        minimum_severity: None,
        diff_paths: None,
        baseline_ref: None,
        staged: false,
        no_baseline: false,
        no_cache: false,
        limit: None,
        offset: None,
        generation: None,
    };
    match provider.call(&request) {
        Ok(CodeResponse::LintDetail {
            summary,
            rules,
            disabled_rules,
            ..
        }) => {
            let repository_count = rules.iter().filter(|r| r.origin == "repository").count();
            let embedded_count = rules.iter().filter(|r| r.origin == "embedded").count();
            serde_json::to_value(LintCatalogGuide {
                mode: "rule_catalog",
                total: summary.rules_evaluated,
                repository_count,
                embedded_count,
                disabled_rules,
                rules,
            })
            .unwrap_or_else(|_| Value::Object(Map::new()))
        }
        _ => Value::Object(Map::new()),
    }
}

fn filter_query_topic_fields(adapter: &Adapter, fields: &mut Map<String, Value>) {
    let enabled = |module: Option<SubsystemId>| {
        module.is_none_or(|m| adapter.modules.is_subsystem_enabled(m))
    };
    if let Some(names) = adapter.modules.compiled_out_names() {
        if let Ok(val) = serde_json::to_value(names) {
            fields.insert("compiled_out".into(), val);
        }
    }
    let topics: Vec<&'static str> = TOPICS
        .iter()
        .filter(|(_, module)| enabled(*module))
        .map(|(topic, _)| *topic)
        .collect();
    if let Ok(val) = serde_json::to_value(topics) {
        fields.insert("topics".into(), val);
    }
    let code_enabled = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
    let docs_enabled = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);
    if !code_enabled {
        for key in [
            "start",
            "sql_schema",
            "symbols",
            "snippets",
            "tests",
            "queries",
            "diagnostics",
            "recovery",
        ] {
            fields.remove(key);
        }
    }
    if !docs_enabled {
        fields.remove("documents");
    }
    if !code_enabled && !docs_enabled {
        fields.remove("pages");
    }
}

fn filter_guide_fields_for_modules(
    topic: &str,
    adapter: &Adapter,
    fields: &mut Map<String, Value>,
) {
    if topic == "query" {
        filter_query_topic_fields(adapter, fields);
    }
    if !adapter
        .modules
        .is_subsystem_enabled(SubsystemId::Blackboard)
    {
        for key in [
            "blackboard_topics",
            "blackboard_gate_targeting",
            "blackboard_schema_version",
            "blackboard",
        ] {
            fields.remove(key);
        }
    }
}

/// Canonical `acdd query analyze` / `code_map_analyze` mode list derived from [`AnalyzeMode::ALL`].
fn analyze_modes() -> String {
    let all: Vec<&str> = AnalyzeMode::ALL.iter().map(AnalyzeMode::as_str).collect();
    all.join("|")
}

/// Canonical lint category list derived from [`LintCategoryWire::ALL`].
fn lint_categories() -> String {
    let all: Vec<&str> = LintCategoryWire::ALL.iter().map(|c| c.as_str()).collect();
    all.join(",")
}

fn scan_roots(root: &Path, adapter: &Adapter) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let options = WalkOptions::default();
    for scan_root in &adapter.roots {
        let abs_root = if scan_root.is_absolute() {
            scan_root.clone()
        } else {
            root.join(scan_root)
        };
        if !abs_root.exists() {
            continue;
        }
        for path in nested_files_ignoring(root, &abs_root, options, adapter.ignored_names.clone()) {
            if let Ok(meta) = std::fs::metadata(&path) {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    (files, bytes)
}

fn lifecycle_recovery() -> LifecycleRecoveryGuide {
    LifecycleRecoveryGuide {
        task_already_claimed: "Node holds an active claim by another worker/session. Resume the owning worker or pass `--force` when taking over a dead local PID (or `--steal-remote`).",
        stale_claim_revision: "Re-claim or fetch the current `claim_revision` via `acdd status` / `acdd show`, then re-run `acdd verify`.",
        task_proof_unobserved: "Run `acdd verify <cursor> --test <target>` under the active claim and current tree before submitting.",
        task_candidate_mismatch: "Working tree drifted from an immutable claim tree or predecessor `need:` tree. Inspect drift, restore via Git or `acdd reopen <node>`, then re-verify.",
        task_not_integrated: "Completed task deltas are missing from the run worktree. Integrate completed task branches into the run worktree (or run `acdd run`) before post-task root gates.",
    }
}

fn blackboard_topics() -> BlackboardTopicsGuide {
    BlackboardTopicsGuide {
        draft: "Exploratory drafts cleared on container receipt.",
        notes: "Non-obvious technical context cleared on container receipt.",
        findings: "Review findings and verified defects.",
        blockers: "Issues preventing active work from proceeding.",
        decisions: "Decisions retained in the delivery receipt.",
        deferred: "Deferred items carried over to run closure.",
    }
}

fn query_guide_mcp() -> QueryGuide {
    QueryGuide {
        start: "Call code_map_overview to identify indexed paths and coverage.",
        sql_schema: "nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id); path_dictionary(path_id, path); edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count); files(path, status, digest, size, language, is_test, generated, path_hash); doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, is_invariant). Paths: FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id. Edge endpoints: FROM edges e JOIN nodes src ON e.src_hash=src.node_hash JOIN nodes dst ON e.dst_hash=dst.node_hash.",
        symbols: "Use acdd_search with FTS terms or prefix* pattern. Compact inspect and explain include signature, docstring, receiver-aware container, inbound/outbound call counts, and up to five direct callers/callees.",
        snippets: "Use acdd_read(selector=...) for digest-verified symbol bodies, or acdd_read(path=..., mode=lines|raw|search|delta|outline) for layered file reads. CLI: acdd read <path> --mode <mode>.",
        tests: "Call code_map_query(operation=\"tests\", selector=...) on a narrow symbol or module; broad scopes are rejected before unbounded traversal.",
        queries: format!(
            "Use code_map_inspect and code_map_explain for symbols, code_map_analyze for diagnostics (mode={}), and code_map_impact for traversal. Use code_map_query for sql, untested, implementations, slice, unwired, duplicates, dead_tails, tests, and prove_removal; pages use limit, offset, and generation.",
            analyze_modes()
        ),
        diagnostics: format!(
            "Call code_map_analyze with target='' for workspace totals (default mode='summary'); cycles require include_cycles=true, and modes {} run read-only graph/Git diagnostics.",
            analyze_modes()
        ),
        documents: "Use acdd_search(scope='docs', include_excerpt=true) to find sections, get_doc with detail='compact' for section outlines, and get_doc with section='...' to read a specific section.",
        pages: "Start with compact detail and a small limit. Continue with the returned next_offset and generation for the same selector and filters.",
        recovery: "On a computation budget error, narrow the selector or path and reduce depth.",
    }
}

fn ast_guide_base() -> AstGuide {
    AstGuide {
        capabilities: AstCapabilitiesGuide {
            complete_syntax: "Patterns that form valid standalone syntax at the grammar root; every profile supports this capability.",
            declaration_without_body: "Declaration patterns omit profile-declared body nodes, including function, type, class, interface, and implementation bodies where supported.",
            fragment_probe: "A profile may wrap root-rejected expressions, calls, macros, or assignments in a probe container, then unwrap only the matched target node.",
            attribute: "A profile may match its declared decorators or annotations layered over declarations.",
        },
        profile_matrix: AstProfileMatrixGuide {
            rust: vec![
                "complete_syntax",
                "declaration_without_body",
                "fragment_probe",
                "attribute",
            ],
            python: vec!["complete_syntax", "declaration_without_body", "attribute"],
            typescript_javascript: vec![
                "complete_syntax",
                "declaration_without_body",
                "attribute",
            ],
            html_vue: vec!["complete_syntax"],
        },
        wildcards: AstWildcardsGuide {
            single: "Capture one syntax node.",
            seq: "Capture a sequence of zero or more syntax nodes.",
        },
        examples: vec![
            "fn $NAME($$$ARGS) {}",
            "client.fetch($ARG)",
            "@$DEC\ndef $NAME($$$ARGS):",
            "<div id=\"$ID\">$$$CHILDREN</div>",
        ],
        diagnostics: "Unsupported fragments and invalid syntax return a structured diagnostic with language, error span, actionable hint, and profile examples.",
    }
}

fn adapter_guide(modules: &'static str) -> AdapterGuide {
    AdapterGuide {
        filename: ACDD_CONFIG_FILE,
        template: init::TEMPLATE,
        keys: vec![
            "preset",
            "roots",
            "docs",
            "ignore",
            "specs",
            "workflows_dirs",
            "state_db",
            "retain_traces",
            "modules",
            "linked_workspaces",
            "owners",
            "aliases",
            "response",
            "limits",
            "sensitive",
            "DEBUG",
        ],
        preset: "Three-layer subsystem preset (`full` default, `index`, `spec`, `state`, `minimal`); `spec` enables CLI `acdd validate`/`roadmap`/`draft` and MCP docs/core tools without creating `.acdd/state.sqlite`.",
        specs: "Map of spec name -> { path, workflow, prefixes, digits } (defaults: milestones -> docs/milestones, plans -> docs/plans); paths must not overlap by components.",
        modules,
        linked_workspaces: "Array of { name, path, enabled?, roots, docs, ignore }; indexes sibling worktrees and resolves cross-repo `depends_on`.",
        default: "Workspace root; `.git`, `.worktrees`, `.acdd` runtime artifacts, and common build directories excluded.",
    }
}

fn gates_guide<E>(steps: Vec<&'static str>, example: E) -> GatesGuide<E> {
    GatesGuide {
        purpose: "Follow the active WorkflowDef's `when:` tag expressions, `pass:`/`fail:` routes, `save:` policy, `checks:`, `context:`, and proof contracts.",
        steps,
        when: "Boolean expression over task tags (`tag`, `!tag`, `&`/`+`, `|`, parentheses); valid on `- tasks:` blocks, `container`s, and `gate`s (root, container, and shard).",
        transitions: "`pass:` and declarative `fail:` (`<gate>` or ordered `{ <kind>: <gate> | { to, reset_context? } }` validated against proof `rejection_kinds`) select next gate targets and optional worker context resets; `max_attempts` caps retries and root/container cycle counts before `escalated`. `independent_from` enforces `worker_id` inequality.",
        persistence: "`git.isolation` (`worktree | in_place` via workflow or `--in-place`) and `git.worktrees` (`manual | managed`). Top-level `save` applies `none | commit`. Gate `save.post` applies `none | commit | snapshot` (`commit` writes an atomic plumbing commit with `Acdd-Claim`; `snapshot` is valid only on leaf task gates); `immutable: true` enforces `current_tree == claim_tree`; `save.report: <relpath>` writes a gate report strictly under `.acdd/reports/*.{md,json}` on pass.",
        verification: "`verify` records `gate_traces` with RFC-8785 SHA-256 `execution_digest` bound to `contract_revision`, resolved commands, `test_target`, `checks:` salts (`index_generation` + `live_files_digest`), and `candidate_tree_before == candidate_tree_after`.",
        example,
        references: vec![
            "docs/reference/tasks.md",
            "docs/reference/workflows.md",
            "docs/reference/cli.md",
        ],
    }
}

fn subtasks_guide<E>(steps: Vec<&'static str>, example: E) -> SubtasksGuide<E> {
    SubtasksGuide {
        purpose: "Track bounded task slices and mandatory terminal evidence before container `receipt: true` gates.",
        steps,
        delivery: SubtasksDeliveryGuide {
            terminal_statuses: vec!["completed", "cancelled"],
            evidence_required_for: vec!["completed", "cancelled"],
            evidence_boundary: "Subtask evidence records what was verified; gate proof still requires observed `acdd verify` traces.",
        },
        example,
        references: vec!["docs/reference/tasks.md", "docs/reference/cli.md"],
    }
}

fn topic_value(root: &Path, topic: &str, adapter: &Adapter) -> Result<Value> {
    match topic {
        "lifecycle" => Ok(serde_json::to_value(LifecycleGuide {
            purpose: "Advance admitted work through its active WorkflowDef (`version: 2`) and observed proof gates.",
            authority: "The resolved WorkflowDef and `acdd_claim` contract + guidance are authoritative. Gate names and transitions are workflow data, not hardcoded stages.",
            steps: vec![
                "Use CLI `acdd roadmap` for cross-spec planning (and CLI `acdd draft <spec> <slug>` to scaffold specs), and `acdd context [<node>]` / `acdd_state(action: \"context\")` to refresh budgeted gate contract/guidance over SQLITE_OPEN_READ_ONLY without mutating claims.",
                "Use `acdd next` / `acdd_state(action: \"next\")` or `acdd status` to discover ready cursors, then `acdd claim` / `acdd_claim` with `node`, `worker_id`, and `worktree`.",
                "Implement strictly inside admitted write scope (`in_write_scope: ALLOWED` in `acdd_read`). Call `acdd verify <cursor> [--test <target>]` / `acdd_verify` to observe fresh trace evidence.",
                "Submit via `acdd submit <cursor> --action pass|reject` / `acdd_submit`. Rejections require structured `findings` (`summary`, `items[]` with `severity`, `message`, `remediation`, and optional `kind` defaulting to `defect`).",
                "For automated DAG execution, run `acdd run [--jobs N]` / `acdd_state(action: \"run\")` (requires role `runner:` commands; returns `WORKFLOW_RUNNER_REQUIRED` when roles use `mode: subagent` without `runner:`). Complete all subtasks with non-empty `evidence` before container receipt gates.",
            ],
            runners: "Role runners receive `ACDD_RUN_ID`, `ACDD_NODE_CURSOR`, `ACDD_CLAIM_REVISION`, `ACDD_WORKER_ID`, `ACDD_AGENT_SESSION_ID`, `ACDD_WORKTREE`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, and `TRACEPARENT`, with rendered ClaimResp delivered over stdin. Verification commands run sanitized without orchestrator env leakage.",
            blackboard: "Use `acdd blackboard` / `acdd_blackboard` for `draft`, `notes`, `findings`, `blockers`, `decisions`, and `deferred` entries.",
            recovery: lifecycle_recovery(),
            example: McpCliExample {
                mcp: McpCallExample {
                    name: ToolId::AcddState.as_str(),
                    arguments: ActionArg { action: "next" },
                },
                cli: "acdd next",
            },
            references: vec!["AGENTS.md", "docs/reference/tasks.md", "docs/reference/cli.md"],
        })?),
        "gates" => Ok(serde_json::to_value(gates_guide(
            vec![
                "Inspect the active workflow and `acdd_claim` contract before running commands or reviews.",
                "Use `acdd verify` / `acdd_verify` to observe `command:`, `call:`, `checks:`, and scope barriers without mutating gate state.",
                "Submit only fresh, claim-bound observations via `acdd submit` / `acdd_submit`.",
            ],
            McpCliExample {
                mcp: McpCallExample {
                    name: ToolId::AcddVerify.as_str(),
                    arguments: VerifyArgs {
                        node: "t1.build",
                        test_target: "tests/seam.rs::case",
                    },
                },
                cli: "acdd verify t1.build --test tests/seam.rs::case",
            },
        ))?),
        "subtasks" => Ok(serde_json::to_value(subtasks_guide(
            vec![
                "Declare concrete subtasks in the spec Markdown (`- [ ] <ref>: <title>`).",
                "Update subtask status via `acdd subtask <task_ref> <subtask_ref> --status in_progress|completed|cancelled [--evidence ...]` or `acdd_state(action: \"subtask\", ...)`.",
                "Every subtask must reach `completed` or `cancelled` with non-empty `evidence` before a `receipt: true` gate passes.",
            ],
            McpCliExample {
                mcp: McpCallExample {
                    name: ToolId::AcddState.as_str(),
                    arguments: NodeActionArgs {
                        action: "show",
                        node: "t1",
                    },
                },
                cli: "acdd show t1",
            },
        ))?),
        "code" => {
            let query = query_guide_mcp();
            let steps = vec![
                query.start.to_owned(),
                query.symbols.to_owned(),
                query.snippets.to_owned(),
                query.queries,
                query.tests.to_owned(),
                query.recovery.to_owned(),
                "Use ast_grep_search for structural patterns; guide ast describes profile capabilities. Treat candidate relationships and lexical test suggestions as navigation, not verified calls or coverage.".to_owned(),
            ];
            Ok(serde_json::to_value(CodeGuide {
                purpose: "Navigate indexed code through the existing query guidance and verified relationships.",
                steps,
                example: McpCliExample {
                    mcp: McpCallExample {
                        name: ToolId::CodeMapOverview.as_str(),
                        arguments: EmptyArgs {},
                    },
                    cli: "acdd query overview",
                },
                references: vec!["docs/reference/mcp-tools.md", "docs/reference/cli.md"],
            })?)
        }
        "adapter" => Ok(serde_json::to_value(adapter_guide(
            "Enable/disable subsystems (`code`, `lint`, `docs`, `spec`, `state`, `blackboard`, `memory`, `domains.<id>`). Disabling `state` physically prevents `state.sqlite` creation and hides the 5 MCP state tools.",
        ))?),
        "docs" => Ok(serde_json::to_value(DocsGuide {
            frontmatter: "---\ndoc_type: architecture\ntitle: Module contract\n---",
            invariant: "> [!IMPORTANT] INV-MODULE-RULE: Document the rule and reference [`symbol.name`](../src/module.rs).",
            types: vec!["architecture", "adr", "guide", "api", "plan"],
            purpose: "Find and read documentation, then author valid metadata, links and invariants.",
            steps: vec![
                "Use `acdd_search(pattern, scope=\"docs\", include_excerpt=true)` to find relevant sections; CLI: `acdd docs search TERM`.",
                "Use `get_doc(path_or_id, detail=compact)` for an outline, then `get_doc(path_or_id, section=...)` or default full `get_doc(path_or_id)` for exact content; CLI: `acdd docs get docs/guide.md`.",
                "Run `code_map_lint(categories=[\"docs\"])` / `acdd docs check` to verify frontmatter, relative links, and uniquely linked symbol/invariant claims.",
            ],
            example: McpCliExample {
                mcp: McpCallExample {
                    name: ToolId::AcddSearch.as_str(),
                    arguments: DocsSearchArgs {
                        pattern: "guide",
                        scope: "docs",
                    },
                },
                cli: "acdd docs search guide",
            },
            references: vec![
                "docs/AGENTS.md",
                "docs/reference/mcp-tools.md",
                "docs/reference/cli.md",
            ],
        })?),
        "acdd" => Ok(serde_json::to_value(AcddGuide {
            purpose: "Execute specs, plans, workflows, or ephemeral `--goal` runs under one unified WorkflowDef engine (`gates_patch:`, `save.report`, `predecessor_proofs`) and 18 static + external DomainProvider plugin tools.",
            steps: vec![
                "Initialize with `acdd init` (selects `inherit: code | base`, writes `.acdd/workflows/default.yaml` and canonical `.gitignore`; auxiliary templates live in `skills/acdd/references/acdd-workflow-examples/`).",
                "Validate workspace config, active workflow, `DomainProvider` capabilities, and active specs with `acdd validate`.",
                "Start a run via `acdd start <spec_path>` or `acdd start --goal \"...\" [--workflow <ref>]`, then claim/verify/submit with flat CLI commands (`claim`, `verify`, `submit`, `next`, `status`, `show`, `clear`, `run`, `tool`) or the 5 MCP state tools (`acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`).",
            ],
            presets: AcddPresetsGuide {
                full: "code + lint + docs + spec + state + blackboard (all 17 static tools)",
                index: "code + lint + docs",
                spec: "spec (CLI validate/roadmap/draft without state.sqlite) + docs (4 MCP tools)",
                state: "state + blackboard + spec",
                minimal: "core only (`acdd_read`, `acdd_guide`)",
            },
            mcp_tools: AcddMcpToolsGuide {
                code: tool_names(&[SubsystemId::Code]),
                lint: tool_names(&[SubsystemId::Lint]),
                docs: tool_names(&[SubsystemId::Docs]),
                core: ToolId::ALL
                    .iter()
                    .filter(|tool| tool.subsystem().is_none())
                    .map(|tool| tool.as_str())
                    .collect(),
                state: tool_names(&[SubsystemId::State, SubsystemId::Blackboard]),
                plugins: "<domain>_<name> from active DomainProviders (also callable via `acdd tool <domain>_<name>`)",
            },
            example: McpCliExample {
                mcp: McpCallExample {
                    name: ToolId::AcddState.as_str(),
                    arguments: ActionArg { action: "status" },
                },
                cli: "acdd status",
            },
            references: vec![
                "docs/adr/0003-unified-profile-graph-and-state-machine.md",
                "docs/adr/0004-domain-provider-spi-and-plugin-tools.md",
                "docs/reference/cli.md",
                "docs/reference/tasks.md",
            ],
            blackboard_topics: blackboard_topics(),
            review_contours: vec![
                "paths",
                "claims",
                "architecture",
                "concurrency",
                "project_isolation",
                "administration",
            ],
            commit_authority: "Follow current user authorization and repository AGENTS.md for commits, integration, and cleanup. Remote publication requires explicit user approval.",
        })?),
        "query" => Ok(serde_json::to_value(query_guide_mcp())?),
        "ast" => Ok(serde_json::to_value(ast_guide_base())?),
        "validate" => {
            let (files, bytes) = scan_roots(root, adapter);
            Ok(serde_json::to_value(ValidateGuide {
                valid: true,
                root: root.to_path_buf(),
                roots: adapter.roots.clone(),
                files,
                bytes,
            })?)
        }
        _ => bail!(
            "unknown guide topic; expected init,adapter,docs,acdd,query,ast,lint,validate,lifecycle,gates,subtasks,code"
        ),
    }
}

fn topic_value_cli(root: &Path, topic: &str, adapter: &Adapter) -> Result<Value> {
    match topic {
        "code" => Ok(serde_json::to_value(CodeCliGuide {
            purpose: "Navigate, inspect, lint, and verify indexed code and docs strictly through the `acdd` CLI.",
            commands: CodeCliCommands {
                read_selector: "acdd read --selector <symbol> [<path> | --path <path>] [--source-offset N] [--detail compact|full]",
                read_modes: "acdd read <path> --mode auto|lines|raw|search|delta|snippet|outline [--start-line N] [--line-count K] [--pattern <pat>] [--baseline <ref>] [--detail compact|full]",
                overview: "acdd query overview [--aspects <list>] [--limit N]",
                search: "acdd query search <pattern> [--path <path>] [--kind <kind>] [--classification production|test|documentation] [--limit N]",
                inspect: "acdd query inspect <selector> [--path <path>] [--show-source] [--show-doc true|false]",
                impact: "acdd query impact [<selector>] [--changes staged|unstaged|head] [--path <path>] [--depth N]",
                explain: "acdd query explain <selector> [--path <path>]",
                analyze: format!(
                    "acdd query analyze [<target>] [--mode {}] [--include-cycles true]",
                    analyze_modes()
                ),
                query_run: "acdd query run duplicates|dead_tails|tests|prove_removal|slice|untested|implementations [<selector>] [--path <path>] [--level symbol|file] [--min-lines N]",
                ast_grep: "acdd ast grep '<pattern>' [--lang <lang>] [--path <path>] [--limit N]",
                lint: format!(
                    "acdd lint [<target>] [--categories {}|all] [--severity warn|error]",
                    lint_categories()
                ),
                docs: "acdd docs search <query> [--doc-type <type>] | acdd docs get <path_or_id> [--detail compact|full] [--section <heading>] | acdd docs check",
                worktree_exec: "acdd -C <worktree> <command> (omit -C when already in that CWD or set ACDD_WORKSPACE_ROOT) | acdd exec [--run <id|name>] [--worker <id>] -- <cmd>",
            },
            steps: vec![
                "Run `acdd query overview` to verify indexed paths and coverage (or `acdd build` to refresh `.acdd/code-map.sqlite`).",
                "Locate declarations via `acdd query search <pattern> [--path <path>]` and inspect signatures, callers, and linked docs via `acdd query inspect|explain|impact`.",
                "Read digest-verified bodies via `acdd read --selector <symbol> [<path>]` and bounded slices via `acdd read <path> --mode lines|search|delta|outline`.",
                "Run structural pattern queries via `acdd ast grep '<pattern>' --lang <lang>` and graph hygiene via `acdd query run duplicates --level symbol --min-lines 5 --path <path>`, `acdd query run dead_tails --path <path>`, and `acdd lint --categories all`.",
                "Target isolated worktrees with `acdd -C .worktrees/<name> ...` (or `export ACDD_WORKSPACE_ROOT=<wt> ACDD_RUN=<run>`) and run build/test commands inside the run worktree with `acdd exec -- <cmd>`.",
            ],
            note: "Treat candidate relationships and lexical test suggestions as navigation, not verified calls or coverage.",
            example: CliExample {
                cli: "acdd query overview",
            },
            references: vec!["docs/reference/cli.md"],
        })?),
        "query" => Ok(serde_json::to_value(QueryGuide {
            start: "Run `acdd query overview` to identify indexed paths and coverage.",
            sql_schema: "nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id); path_dictionary(path_id, path); edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count); files(path, status, digest, size, language, is_test, generated, path_hash); doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, is_invariant). Paths: FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id. Edge endpoints: FROM edges e JOIN nodes src ON e.src_hash=src.node_hash JOIN nodes dst ON e.dst_hash=dst.node_hash.",
            symbols: "Use `acdd query search <pattern> [--path <path>]` (FTS or prefix*) and `acdd query inspect|explain <selector>` for signatures, docstrings, and direct callers/callees.",
            snippets: "Use `acdd read --selector <symbol> [<path>]` for verified symbol bodies, or `acdd read <path> --mode auto|lines|raw|search|delta|snippet|outline` for layered file reads.",
            tests: "Run `acdd query run tests <selector>` or `acdd query tests <selector>` on a narrow symbol or module.",
            queries: format!(
                "Use `acdd query impact <selector>`, `acdd query analyze [<target>] --mode {}`, `acdd query run duplicates|dead_tails|tests|prove_removal|slice|untested|implementations`, `acdd ast grep '<pattern>'`, and `acdd lint --categories all`.",
                analyze_modes()
            ),
            diagnostics: "Run `acdd query analyze --mode summary --include-cycles true` and `acdd lint --categories all` for workspace diagnostics.".to_owned(),
            documents: "Use `acdd docs search <query>` and `acdd docs get <path_or_id> [--detail compact|full] [--section <heading>]`.",
            pages: "Start with compact detail and a small `--limit`; continue with `--offset` and `--generation` for the same selector and filters.",
            recovery: "On a computation budget error, narrow the selector or `--path` and reduce `--depth`; run inside worktrees via `-C <worktree>` or `acdd exec -- <cmd>`.",
        })?),
        "ast" => Ok(serde_json::to_value(AstCliGuide {
            base: ast_guide_base(),
            purpose: "Search workspace files with structural tree-sitter AST patterns via `acdd ast grep`.",
            steps: vec![
                "Run `acdd ast grep '<pattern>' [--lang <lang>] [--path <path>] [--limit N]`.",
                "Use `$NAME` for single-node captures and `$$$SEQ` for sequence captures.",
            ],
            cli: "acdd ast grep '<pattern>' --lang <lang> [--path <path>] [--limit N]",
            example: CliExample {
                cli: "acdd ast grep 'fn $NAME($$$ARGS) {}' --lang rust",
            },
            references: vec!["docs/reference/cli.md"],
        })?),
        "docs" => Ok(serde_json::to_value(DocsGuide {
            frontmatter: "---\ndoc_type: architecture\ntitle: Module contract\n---",
            invariant: "> [!IMPORTANT] INV-MODULE-RULE: Document the rule and reference [`symbol.name`](../src/module.rs).",
            types: vec!["architecture", "adr", "guide", "api", "plan"],
            purpose: "Find and read documentation via CLI, then author valid metadata, links, and invariants.",
            steps: vec![
                "Run `acdd docs search <query> [--doc-type <type>] [--component <prefix>]` to find relevant sections.",
                "Run `acdd docs get <path_or_id> --detail compact` for an outline, then `--section <heading>` or default full `acdd docs get <path_or_id>` for exact content.",
                "Run `acdd docs check` / `acdd lint --categories docs` to verify links and invariants.",
            ],
            example: CliExample {
                cli: "acdd docs search guide",
            },
            references: vec!["docs/AGENTS.md", "docs/reference/cli.md"],
        })?),
        "lifecycle" => Ok(serde_json::to_value(LifecycleGuide {
            purpose: "Advance admitted work through its active WorkflowDef (`version: 2`) and observed proof gates via CLI.",
            authority: "The resolved WorkflowDef and `acdd claim` contract + guidance are authoritative. Gate names and transitions are workflow data, not hardcoded stages.",
            steps: vec![
                "Use `acdd roadmap` for cross-spec planning, `acdd draft` to scaffold specs, and `acdd context [<node>]` to inspect budgeted gate context read-only without mutating claims.",
                "Use `acdd next` or `acdd status` to discover ready cursors, then `acdd claim <cursor> --worker <id> --worktree <path>`.",
                "Implement strictly inside admitted write scope and run `acdd verify <cursor> [--test <target>]` and `acdd exec -- <cmd>` inside the worktree.",
                "Submit via `acdd submit <cursor> --action pass|reject` (with structured `--findings` JSON on reject), and complete subtasks via `acdd subtask` with non-empty `--evidence` before receipt gates.",
                "For automated DAG execution, run `acdd run [--jobs N]` (requires role `runner:` commands; returns `WORKFLOW_RUNNER_REQUIRED` when roles use `mode: subagent` without `runner:`).",
            ],
            runners: "Role runners receive `ACDD_RUN_ID`, `ACDD_NODE_CURSOR`, `ACDD_CLAIM_REVISION`, `ACDD_WORKER_ID`, `ACDD_AGENT_SESSION_ID`, `ACDD_WORKTREE`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, and `TRACEPARENT`, with rendered ClaimResp delivered over stdin. Verification commands run sanitized without orchestrator env leakage.",
            blackboard: "Use `acdd blackboard --action read [--topic <topic>]` or `acdd blackboard --action post --topic <topic> --author <id> --payload <text> [--node <cursor>] [--recipient-node <cursor>]` for `draft`, `notes`, `findings`, `blockers`, `decisions`, and `deferred` entries.",
            recovery: lifecycle_recovery(),
            example: CliExample { cli: "acdd next" },
            references: vec!["AGENTS.md", "docs/reference/tasks.md", "docs/reference/cli.md"],
        })?),
        "acdd" => Ok(serde_json::to_value(AcddCliGuide {
            purpose: "Execute specs, plans, workflows, or ephemeral `--goal` runs under one unified WorkflowDef engine and flat `acdd` CLI.",
            steps: vec![
                "Initialize with `acdd init` (selects `inherit: code | base`, writes `.acdd/workflows/default.yaml` and canonical `.gitignore`; auxiliary templates live in `skills/acdd/references/acdd-workflow-examples/`).",
                "Validate workspace config, active workflow, `DomainProvider` capabilities, and active specs with `acdd validate`.",
                "Start a run via `acdd start <spec_path>` or `acdd start --goal \"...\" [--workflow <ref>]`, then claim/verify/submit with flat CLI commands (`claim`, `verify`, `submit`, `next`, `status`, `show`, `context`, `clear`, `run`, `tool`).",
            ],
            cli_commands: AcddCliCommandsGuide {
                code: vec![
                    "acdd query overview",
                    "acdd query search",
                    "acdd query inspect",
                    "acdd query impact",
                    "acdd query analyze",
                    "acdd query explain",
                    "acdd query run",
                    "acdd lint",
                    "acdd ast grep",
                ],
                docs: vec!["acdd docs get", "acdd docs search", "acdd docs check"],
                spec: vec!["acdd validate", "acdd roadmap", "acdd draft"],
                core: vec!["acdd read", "acdd guide", "acdd exec"],
                state: vec![
                    "acdd start",
                    "acdd status",
                    "acdd list",
                    "acdd show",
                    "acdd context",
                    "acdd next",
                    "acdd claim",
                    "acdd verify",
                    "acdd submit",
                    "acdd extend-scope",
                    "acdd reopen",
                    "acdd sync",
                    "acdd subtask",
                    "acdd blackboard",
                    "acdd clear",
                    "acdd run",
                ],
                plugins: "acdd tool <domain>_<name> --args '{...}' from active DomainProviders",
            },
            example: CliExample { cli: "acdd status" },
            references: vec![
                "docs/adr/0003-unified-profile-graph-and-state-machine.md",
                "docs/adr/0004-domain-provider-spi-and-plugin-tools.md",
                "docs/reference/cli.md",
                "docs/reference/tasks.md",
            ],
            blackboard_topics: blackboard_topics(),
            review_contours: vec![
                "paths",
                "claims",
                "architecture",
                "concurrency",
                "project_isolation",
                "administration",
            ],
            commit_authority: "Follow current user authorization and repository AGENTS.md for commits, integration, and cleanup. Remote publication requires explicit user approval.",
        })?),
        "gates" => Ok(serde_json::to_value(gates_guide(
            vec![
                "Inspect the active workflow and `acdd claim` / `acdd context` output before running commands or reviews.",
                "Use `acdd verify <cursor> [--test <target>]` to observe `command:`, `call:`, `checks:`, and scope barriers without mutating gate state.",
                "Submit only fresh, claim-bound observations via `acdd submit <cursor> --action pass|reject`.",
            ],
            CliExample {
                cli: "acdd verify t1.build --test tests/seam.rs::case",
            },
        ))?),
        "subtasks" => Ok(serde_json::to_value(subtasks_guide(
            vec![
                "Declare concrete subtasks in the spec Markdown (`- [ ] <ref>: <title>`).",
                "Update subtask status via `acdd subtask <task_ref> <subtask_ref> --status in_progress|completed|cancelled [--evidence ...]`.",
                "Every subtask must reach `completed` or `cancelled` with non-empty `evidence` before a `receipt: true` gate passes.",
            ],
            CliExample {
                cli: "acdd show t1",
            },
        ))?),
        "adapter" => Ok(serde_json::to_value(adapter_guide(
            "Enable/disable subsystems (`code`, `docs`, `spec`, `state`, `blackboard`, `domains.<id>`). Disabling `state` physically prevents `state.sqlite` creation and state commands.",
        ))?),
        other => topic_value(root, other, adapter),
    }
}

/// Wire names of the tools owned by `owners`, in declaration order.
fn tool_names(owners: &[SubsystemId]) -> Vec<&'static str> {
    ToolId::ALL
        .iter()
        .filter(|tool| tool.subsystem().is_some_and(|id| owners.contains(&id)))
        .map(|tool| tool.as_str())
        .collect()
}
