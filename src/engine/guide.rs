//! Built-in CLI and MCP guidance topics; `init` delegates to [`super::init`].

use super::init;
use acdd_code::{reader::codemap::CodeMapReader, scanner, spectrum::analyze::AnalyzeMode};
use acdd_core::subsystems::{SubsystemId, ToolId};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::path::Path;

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

/// Produce guide content using the invocation's selected configuration.
pub fn run(root: &Path, topic: &str, force: bool) -> Result<Value> {
    let root = scanner::canonical_root(root)?;
    if topic.trim() == "init" {
        return init::initialize(&root, force);
    }
    let explicit_config = std::env::var_os("ACDD_CONFIG").map(std::path::PathBuf::from);
    let (adapter, lint) = scanner::load_workspace(&root, explicit_config.as_deref())?;
    run_with_adapter(&root, topic, force, &adapter, &lint, None)
}

/// Produce the same guide from an already resolved CLI or MCP adapter; the `lint` topic reads
/// persisted rules from the caller-admitted `reader`.
pub(crate) fn run_with_adapter(
    root: &Path,
    topic: &str,
    force: bool,
    adapter: &scanner::Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    reader: Option<&CodeMapReader>,
) -> Result<Value> {
    run_with_adapter_mode(root, topic, force, false, adapter, lint, reader)
}

/// Produce guide content using an already resolved adapter, optionally formatted for CLI-only callers (`cli_only`).
pub(crate) fn run_with_adapter_mode(
    root: &Path,
    topic: &str,
    force: bool,
    cli_only: bool,
    adapter: &scanner::Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    reader: Option<&CodeMapReader>,
) -> Result<Value> {
    let root = scanner::canonical_root(root)?;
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
        return Ok(json!({}));
    }
    let mut value = if topic == "lint" {
        lint_catalog(reader, lint)?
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

/// Rule catalog of the `lint` topic; the topic is disabled when the `lint` feature is not compiled.
#[cfg(feature = "lint")]
fn lint_catalog(
    reader: Option<&CodeMapReader>,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
) -> Result<Value> {
    let catalog = acdd_code::spectrum::lint::rule_catalog(reader, Some(lint), None, None, None)?;
    Ok(serde_json::to_value(&catalog)?)
}

#[cfg(not(feature = "lint"))]
fn lint_catalog(
    _: Option<&CodeMapReader>,
    _: &acdd_code::lint_contract::ArchitectureConfig,
) -> Result<Value> {
    Ok(json!({}))
}

fn filter_guide_fields_for_modules(
    topic: &str,
    adapter: &scanner::Adapter,
    fields: &mut serde_json::Map<String, Value>,
) {
    let enabled = |module: Option<SubsystemId>| {
        module.is_none_or(|m| adapter.modules.is_subsystem_enabled(m))
    };
    if topic == "query" {
        if let Some(names) = adapter.modules.compiled_out_names() {
            fields.insert("compiled_out".into(), json!(names));
        }
        fields.insert(
            "topics".into(),
            json!(TOPICS
                .iter()
                .filter(|(_, module)| enabled(*module))
                .map(|(topic, _)| *topic)
                .collect::<Vec<_>>()),
        );
        if !adapter.modules.is_subsystem_enabled(SubsystemId::Code) {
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
        if !adapter.modules.is_subsystem_enabled(SubsystemId::Docs) {
            fields.remove("documents");
        }
        if !adapter.modules.is_subsystem_enabled(SubsystemId::Code)
            && !adapter.modules.is_subsystem_enabled(SubsystemId::Docs)
        {
            fields.remove("pages");
        }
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

/// Canonical lint category list derived from `acdd_code::lint_contract::LintCategory::ALL` (empty without the `lint` feature).
fn lint_categories() -> String {
    #[cfg(feature = "lint")]
    let all: Vec<&str> = acdd_code::lint_contract::LintCategory::ALL
        .iter()
        .map(|c| c.as_str())
        .collect();
    #[cfg(not(feature = "lint"))]
    let all: Vec<&str> = Vec::new();
    all.join(",")
}

fn topic_value(root: &Path, topic: &str, adapter: &scanner::Adapter) -> Result<Value> {
    match topic {
        "lifecycle" => Ok(json!({
            "purpose": "Advance admitted work through its active WorkflowDef (`version: 2`) and observed proof gates.",
            "authority": "The resolved WorkflowDef and `acdd_claim` contract + guidance are authoritative. Gate names and transitions are workflow data, not hardcoded stages.",
            "steps": [
                "Use CLI `acdd roadmap` for cross-spec planning (and CLI `acdd draft <spec> <slug>` to scaffold specs), and `acdd context [<node>]` / `acdd_state(action: \"context\")` to refresh budgeted gate contract/guidance over SQLITE_OPEN_READ_ONLY without mutating claims.",
                "Use `acdd next` / `acdd_state(action: \"next\")` or `acdd status` to discover ready cursors, then `acdd claim` / `acdd_claim` with `node`, `worker_id`, and `worktree`.",
                "Implement strictly inside admitted write scope (`in_write_scope: ALLOWED` in `acdd_read`). Call `acdd verify <cursor> [--test <target>]` / `acdd_verify` to observe fresh trace evidence.",
                "Submit via `acdd submit <cursor> --action pass|reject` / `acdd_submit`. Rejections require structured `findings` (`summary`, `items[]` with `severity`, `message`, `remediation`, and optional `kind` defaulting to `defect`).",
                "For automated DAG execution, run `acdd run [--jobs N]` / `acdd_state(action: \"run\")` (requires role `runner:` commands; returns `WORKFLOW_RUNNER_REQUIRED` when roles use `mode: subagent` without `runner:`). Complete all subtasks with non-empty `evidence` before container receipt gates."
            ],
            "runners": "Role runners receive `ACDD_RUN_ID`, `ACDD_NODE_CURSOR`, `ACDD_CLAIM_REVISION`, `ACDD_WORKER_ID`, `ACDD_AGENT_SESSION_ID`, `ACDD_WORKTREE`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, and `TRACEPARENT`, with rendered ClaimResp delivered over stdin. Verification commands run sanitized without orchestrator env leakage.",
            "blackboard": "Use `acdd blackboard` / `acdd_blackboard` for `draft`, `notes`, `findings`, `blockers`, `decisions`, and `deferred` entries.",
            "recovery": {
                "TASK_ALREADY_CLAIMED": "Node holds an active claim by another worker/session. Resume the owning worker or pass `--force` when taking over a dead local PID (or `--steal-remote`).",
                "STALE_CLAIM_REVISION": "Re-claim or fetch the current `claim_revision` via `acdd status` / `acdd show`, then re-run `acdd verify`.",
                "TASK_PROOF_UNOBSERVED": "Run `acdd verify <cursor> --test <target>` under the active claim and current tree before submitting.",
                "TASK_CANDIDATE_MISMATCH": "Working tree drifted from an immutable claim tree or predecessor `need:` tree. Inspect drift, restore via Git or `acdd reopen <node>`, then re-verify.",
                "TASK_NOT_INTEGRATED": "Completed task deltas are missing from the run worktree. Integrate completed task branches into the run worktree (or run `acdd run`) before post-task root gates."
            },
            "example": {
                "mcp": { "name": ToolId::AcddState.as_str(), "arguments": { "action": "next" } },
                "cli": "acdd next"
            },
            "references": ["AGENTS.md", "docs/reference/tasks.md", "docs/reference/cli.md"]
        })),
        "gates" => Ok(json!({
            "purpose": "Follow the active WorkflowDef's `when:` tag expressions, `pass:`/`fail:` routes, `save:` policy, `checks:`, `context:`, and proof contracts.",
            "steps": [
                "Inspect the active workflow and `acdd_claim` contract before running commands or reviews.",
                "Use `acdd verify` / `acdd_verify` to observe `command:`, `call:`, `checks:`, and scope barriers without mutating gate state.",
                "Submit only fresh, claim-bound observations via `acdd submit` / `acdd_submit`."
            ],
            "when": "Boolean expression over task tags (`tag`, `!tag`, `&`/`+`, `|`, parentheses); valid on `- tasks:` blocks, `container`s, and `gate`s (root, container, and shard).",
            "transitions": "`pass:` and declarative `fail:` (`<gate>` or ordered `{ <kind>: <gate> | { to, reset_context? } }` validated against proof `rejection_kinds`) select next gate targets and optional worker context resets; `max_attempts` caps retries and root/container cycle counts before `escalated`. `independent_from` enforces `worker_id` inequality.",
            "persistence": "`git.isolation` (`worktree | in_place` via workflow or `--in-place`) and `git.worktrees` (`manual | managed`). Top-level `save` applies `none | commit`. Gate `save.post` applies `none | commit | snapshot` (`commit` writes an atomic plumbing commit with `Acdd-Claim`; `snapshot` is valid only on leaf task gates); `immutable: true` enforces `current_tree == claim_tree`; `save.report: <relpath>` writes a gate report strictly under `.acdd/reports/*.{md,json}` on pass.",
            "verification": "`verify` records `gate_traces` with RFC-8785 SHA-256 `execution_digest` bound to `contract_revision`, resolved commands, `test_target`, `checks:` salts (`index_generation` + `live_files_digest`), and `candidate_tree_before == candidate_tree_after`.",
            "example": {
                "mcp": { "name": ToolId::AcddVerify.as_str(), "arguments": { "node": "t1.build", "test_target": "tests/seam.rs::case" } },
                "cli": "acdd verify t1.build --test tests/seam.rs::case"
            },
            "references": ["docs/reference/tasks.md", "docs/reference/workflows.md", "docs/reference/cli.md"]
        })),
        "subtasks" => Ok(json!({
            "purpose": "Track bounded task slices and mandatory terminal evidence before container `receipt: true` gates.",
            "steps": [
                "Declare concrete subtasks in the spec Markdown (`- [ ] <ref>: <title>`).",
                "Update subtask status via `acdd subtask <task_ref> <subtask_ref> --status in_progress|completed|cancelled [--evidence ...]` or `acdd_state(action: \"subtask\", ...)`.",
                "Every subtask must reach `completed` or `cancelled` with non-empty `evidence` before a `receipt: true` gate passes."
            ],
            "delivery": {
                "terminal_statuses": ["completed", "cancelled"],
                "evidence_required_for": ["completed", "cancelled"],
                "evidence_boundary": "Subtask evidence records what was verified; gate proof still requires observed `acdd verify` traces."
            },
            "example": {
                "mcp": { "name": ToolId::AcddState.as_str(), "arguments": { "action": "show", "node": "t1" } },
                "cli": "acdd show t1"
            },
            "references": ["docs/reference/tasks.md", "docs/reference/cli.md"]
        })),
        "code" => {
            let query = topic_value(root, "query", adapter)?;
            let mut steps = ["start", "symbols", "snippets", "queries", "tests", "recovery"]
                .into_iter()
                .map(|key| query[key].clone())
                .collect::<Vec<_>>();
            steps.push(json!("Use ast_grep_search for structural patterns; guide ast describes profile capabilities. Treat candidate relationships and lexical test suggestions as navigation, not verified calls or coverage."));
            Ok(json!({
                "purpose": "Navigate indexed code through the existing query guidance and verified relationships.",
                "steps": steps,
                "example": { "mcp": { "name": ToolId::CodeMapOverview.as_str(), "arguments": {} }, "cli": "acdd query overview" },
                "references": ["docs/reference/mcp-tools.md", "docs/reference/cli.md"]
            }))
        }
        "adapter" => Ok(json!({
            "filename": acdd_core::config::ACDD_CONFIG_FILE,
            "template": init::TEMPLATE,
            "keys": [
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
                "DEBUG"
            ],
            "preset": "Three-layer subsystem preset (`full` default, `index`, `spec`, `state`, `minimal`); `spec` enables CLI `acdd validate`/`roadmap`/`draft` and MCP docs/core tools without creating `.acdd/state.sqlite`.",
            "specs": "Map of spec name -> { path, workflow, prefixes, digits } (defaults: milestones -> docs/milestones, plans -> docs/plans); paths must not overlap by components.",
            "modules": "Enable/disable subsystems (`code`, `lint`, `docs`, `spec`, `state`, `blackboard`, `memory`, `domains.<id>`). Disabling `state` physically prevents `state.sqlite` creation and hides the 5 MCP state tools.",
            "linked_workspaces": "Array of { name, path, enabled?, roots, docs, ignore }; indexes sibling worktrees and resolves cross-repo `depends_on`.",
            "default": "Workspace root; `.git`, `.worktrees`, `.acdd` runtime artifacts, and common build directories excluded."
        })),
        "docs" => Ok(json!({
            "frontmatter": "---\ndoc_type: architecture\ntitle: Module contract\n---",
            "invariant": "> [!IMPORTANT] INV-MODULE-RULE: Document the rule and reference [`symbol.name`](../src/module.rs).",
            "types": ["architecture", "adr", "guide", "api", "plan"],
            "purpose": "Find and read documentation, then author valid metadata, links and invariants.",
            "steps": [
                "Use `acdd_search(pattern, scope=\"docs\", include_excerpt=true)` to find relevant sections; CLI: `acdd docs search TERM`.",
                "Use `get_doc(path_or_id, detail=compact)` for an outline, then `get_doc(path_or_id, section=...)` or default full `get_doc(path_or_id)` for exact content; CLI: `acdd docs get docs/guide.md`.",
                "Run `code_map_lint(categories=[\"docs\"])` / `acdd docs check` to verify frontmatter, relative links, and uniquely linked symbol/invariant claims."
            ],
            "example": { "mcp": { "name": ToolId::AcddSearch.as_str(), "arguments": { "pattern": "guide", "scope": "docs" } }, "cli": "acdd docs search guide" },
            "references": ["docs/AGENTS.md", "docs/reference/mcp-tools.md", "docs/reference/cli.md"]
        })),
        "acdd" => Ok(json!({
            "purpose": "Execute specs, plans, workflows, or ephemeral `--goal` runs under one unified WorkflowDef engine (`gates_patch:`, `save.report`, `predecessor_proofs`) and 17 static + external DomainProvider plugin tools.",
            "steps": [
                "Initialize with `acdd init` (selects `inherit: code | base`, writes `.acdd/workflows/default.yaml` and canonical `.gitignore`; auxiliary templates live in `skills/acdd/references/acdd-workflow-examples/`).",
                "Validate workspace config, active workflow, `DomainProvider` capabilities, and active specs with `acdd validate`.",
                "Start a run via `acdd start <spec_path>` or `acdd start --goal \"...\" [--workflow <ref>]`, then claim/verify/submit with flat CLI commands (`claim`, `verify`, `submit`, `next`, `status`, `show`, `clear`, `run`, `tool`) or the 5 MCP state tools (`acdd_state`, `acdd_claim`, `acdd_verify`, `acdd_submit`, `acdd_blackboard`)."
            ],
            "presets": {
                "full": "code + lint + docs + spec + state + blackboard (all 17 static tools)",
                "index": "code + lint + docs",
                "spec": "spec (CLI validate/roadmap/draft without state.sqlite) + docs (4 MCP tools)",
                "state": "state + blackboard + spec",
                "minimal": "core only (`acdd_read`, `acdd_guide`)"
            },
            "mcp_tools": {
                "code": tool_names(&[SubsystemId::Code]),
                "lint": tool_names(&[SubsystemId::Lint]),
                "docs": tool_names(&[SubsystemId::Docs]),
                "core": ToolId::ALL.iter().filter(|tool| tool.subsystem().is_none()).map(|tool| tool.as_str()).collect::<Vec<_>>(),
                "state": tool_names(&[SubsystemId::State, SubsystemId::Blackboard]),
                "plugins": "<domain>_<name> from active DomainProviders (also callable via `acdd tool <domain>_<name>`)"
            },
            "example": { "mcp": { "name": ToolId::AcddState.as_str(), "arguments": { "action": "status" } }, "cli": "acdd status" },
            "references": ["docs/adr/0003-unified-profile-graph-and-state-machine.md", "docs/adr/0004-domain-provider-spi-and-plugin-tools.md", "docs/reference/cli.md", "docs/reference/tasks.md"],
            "blackboard_topics": {
                "draft": "Exploratory drafts cleared on container receipt.",
                "notes": "Non-obvious technical context cleared on container receipt.",
                "findings": "Review findings and verified defects.",
                "blockers": "Issues preventing active work from proceeding.",
                "decisions": "Decisions retained in the delivery receipt.",
                "deferred": "Deferred items carried over to run closure."
            },
            "review_contours": ["paths", "claims", "architecture", "concurrency", "project_isolation", "administration"],
            "commit_authority": "Follow current user authorization and repository AGENTS.md for commits, integration, and cleanup. Remote publication requires explicit user approval."
        })),
        "query" => Ok(json!({
            "start": "Call code_map_overview to identify indexed paths and coverage.",
            "sql_schema": "nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id); path_dictionary(path_id, path); edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count); files(path, status, digest, size, language, is_test, generated, path_hash); doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, is_invariant). Paths: FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id. Edge endpoints: FROM edges e JOIN nodes src ON e.src_hash=src.node_hash JOIN nodes dst ON e.dst_hash=dst.node_hash.",
            "symbols": "Use acdd_search with FTS terms or prefix* pattern. Compact inspect and explain include signature, docstring, receiver-aware container, inbound/outbound call counts, and up to five direct callers/callees.",
            "snippets": "Use acdd_read(selector=...) for digest-verified symbol bodies, or acdd_read(path=..., mode=lines|raw|search|delta|outline) for layered file reads. CLI: acdd read <path> --mode <mode>.",
            "tests": "Call code_map_query(operation=\"tests\", selector=...) on a narrow symbol or module; broad scopes are rejected before unbounded traversal.",
            "queries": format!("Use code_map_inspect and code_map_explain for symbols, code_map_analyze for diagnostics (mode={}), and code_map_impact for traversal. Use code_map_query for sql, untested, implementations, slice, unwired, duplicates, dead_tails, tests, and prove_removal; pages use limit, offset, and generation.", analyze_modes()),
            "diagnostics": format!("Call code_map_analyze with target='' for workspace totals (default mode='summary'); cycles require include_cycles=true, and modes {} run read-only graph/Git diagnostics.", analyze_modes()),
            "documents": "Use acdd_search(scope='docs', include_excerpt=true) to find sections, get_doc with detail='compact' for section outlines, and get_doc with section='...' to read a specific section.",
            "pages": "Start with compact detail and a small limit. Continue with the returned next_offset and generation for the same selector and filters.",
            "recovery": "On a computation budget error, narrow the selector or path and reduce depth."
        })),
        "ast" => Ok(json!({
            "capabilities": {
                "complete_syntax": "Patterns that form valid standalone syntax at the grammar root; every profile supports this capability.",
                "declaration_without_body": "Declaration patterns omit profile-declared body nodes, including function, type, class, interface, and implementation bodies where supported.",
                "fragment_probe": "A profile may wrap root-rejected expressions, calls, macros, or assignments in a probe container, then unwrap only the matched target node.",
                "attribute": "A profile may match its declared decorators or annotations layered over declarations."
            },
            "profile_matrix": {
                "rust": ["complete_syntax", "declaration_without_body", "fragment_probe", "attribute"],
                "python": ["complete_syntax", "declaration_without_body", "attribute"],
                "typescript_javascript": ["complete_syntax", "declaration_without_body", "attribute"],
                "html_vue": ["complete_syntax"]
            },
            "wildcards": {
                "$NAME": "Capture one syntax node.",
                "$$$SEQ": "Capture a sequence of zero or more syntax nodes."
            },
            "examples": ["fn $NAME($$$ARGS) {}", "client.fetch($ARG)", "@$DEC\ndef $NAME($$$ARGS):", "<div id=\"$ID\">$$$CHILDREN</div>"],
            "diagnostics": "Unsupported fragments and invalid syntax return a structured diagnostic with language, error span, actionable hint, and profile examples."
        })),
        "validate" => {
            let scan = scanner::scan_with_adapter(root, adapter)?;
            Ok(json!({
                "valid": true,
                "root": root,
                "roots": adapter.roots,
                "files": scan.files,
                "bytes": scan.bytes
            }))
        }
        _ => bail!(
            "unknown guide topic; expected init,adapter,docs,acdd,query,ast,lint,validate,lifecycle,gates,subtasks,code"
        ),
    }
}

fn topic_value_cli(root: &Path, topic: &str, adapter: &scanner::Adapter) -> Result<Value> {
    match topic {
        "code" => Ok(json!({
            "purpose": "Navigate, inspect, lint, and verify indexed code and docs strictly through the `acdd` CLI.",
            "commands": {
                "read_selector": "acdd read --selector <symbol> [<path> | --path <path>] [--source-offset N] [--detail compact|full]",
                "read_modes": "acdd read <path> --mode auto|lines|raw|search|delta|snippet|outline [--start-line N] [--line-count K] [--pattern <pat>] [--baseline <ref>] [--detail compact|full]",
                "overview": "acdd query overview [--aspects <list>] [--limit N]",
                "search": "acdd query search <pattern> [--path <path>] [--kind <kind>] [--classification production|test|documentation] [--limit N]",
                "inspect": "acdd query inspect <selector> [--path <path>] [--show-source] [--show-doc true|false]",
                "impact": "acdd query impact [<selector>] [--changes staged|unstaged|head] [--path <path>] [--depth N]",
                "explain": "acdd query explain <selector> [--path <path>]",
                "analyze": format!("acdd query analyze [<target>] [--mode {}] [--include-cycles true]", analyze_modes()),
                "query_run": "acdd query run duplicates|dead_tails|tests|prove_removal|slice|untested|implementations [<selector>] [--path <path>] [--level symbol|file] [--min-lines N]",
                "ast_grep": "acdd ast grep '<pattern>' [--lang <lang>] [--path <path>] [--limit N]",
                "lint": format!("acdd lint [<target>] [--categories {}|all] [--severity warn|error]", lint_categories()),
                "docs": "acdd docs search <query> [--doc-type <type>] | acdd docs get <path_or_id> [--detail compact|full] [--section <heading>] | acdd docs check",
                "worktree_exec": "acdd -C <worktree> <command> (omit -C when already in that CWD or set ACDD_WORKSPACE_ROOT) | acdd exec [--run <id|name>] [--worker <id>] -- <cmd>"
            },
            "steps": [
                "Run `acdd query overview` to verify indexed paths and coverage (or `acdd build` to refresh `.acdd/code-map.sqlite`).",
                "Locate declarations via `acdd query search <pattern> [--path <path>]` and inspect signatures, callers, and linked docs via `acdd query inspect|explain|impact`.",
                "Read digest-verified bodies via `acdd read --selector <symbol> [<path>]` and bounded slices via `acdd read <path> --mode lines|search|delta|outline`.",
                "Run structural pattern queries via `acdd ast grep '<pattern>' --lang <lang>` and graph hygiene via `acdd query run duplicates --level symbol --min-lines 5 --path <path>`, `acdd query run dead_tails --path <path>`, and `acdd lint --categories all`.",
                "Target isolated worktrees with `acdd -C .worktrees/<name> ...` (or `export ACDD_WORKSPACE_ROOT=<wt> ACDD_RUN=<run>`) and run build/test commands inside the run worktree with `acdd exec -- <cmd>`."
            ],
            "note": "Treat candidate relationships and lexical test suggestions as navigation, not verified calls or coverage.",
            "example": { "cli": "acdd query overview" },
            "references": ["docs/reference/cli.md"]
        })),
        "query" => Ok(json!({
            "start": "Run `acdd query overview` to identify indexed paths and coverage.",
            "sql_schema": "nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id); path_dictionary(path_id, path); edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count); files(path, status, digest, size, language, is_test, generated, path_hash); doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, is_invariant). Paths: FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id. Edge endpoints: FROM edges e JOIN nodes src ON e.src_hash=src.node_hash JOIN nodes dst ON e.dst_hash=dst.node_hash.",
            "symbols": "Use `acdd query search <pattern> [--path <path>]` (FTS or prefix*) and `acdd query inspect|explain <selector>` for signatures, docstrings, and direct callers/callees.",
            "snippets": "Use `acdd read --selector <symbol> [<path>]` for verified symbol bodies, or `acdd read <path> --mode auto|lines|raw|search|delta|snippet|outline` for layered file reads.",
            "tests": "Run `acdd query run tests <selector>` or `acdd query tests <selector>` on a narrow symbol or module.",
            "queries": format!("Use `acdd query impact <selector>`, `acdd query analyze [<target>] --mode {}`, `acdd query run duplicates|dead_tails|tests|prove_removal|slice|untested|implementations`, `acdd ast grep '<pattern>'`, and `acdd lint --categories all`.", analyze_modes()),
            "diagnostics": "Run `acdd query analyze --mode summary --include-cycles true` and `acdd lint --categories all` for workspace diagnostics.",
            "documents": "Use `acdd docs search <query>` and `acdd docs get <path_or_id> [--detail compact|full] [--section <heading>]`.",
            "pages": "Start with compact detail and a small `--limit`; continue with `--offset` and `--generation` for the same selector and filters.",
            "recovery": "On a computation budget error, narrow the selector or `--path` and reduce `--depth`; run inside worktrees via `-C <worktree>` or `acdd exec -- <cmd>`."
        })),
        "ast" => {
            let mut val = topic_value(root, "ast", adapter)?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "purpose".into(),
                    json!("Search workspace files with structural tree-sitter AST patterns via `acdd ast grep`."),
                );
                obj.insert(
                    "steps".into(),
                    json!([
                        "Run `acdd ast grep '<pattern>' [--lang <lang>] [--path <path>] [--limit N]`.",
                        "Use `$NAME` for single-node captures and `$$$SEQ` for sequence captures."
                    ]),
                );
                obj.insert(
                    "cli".into(),
                    json!("acdd ast grep '<pattern>' --lang <lang> [--path <path>] [--limit N]"),
                );
                obj.insert(
                    "example".into(),
                    json!({ "cli": "acdd ast grep 'fn $NAME($$$ARGS) {}' --lang rust" }),
                );
                obj.insert("references".into(), json!(["docs/reference/cli.md"]));
            }
            Ok(val)
        }
        "docs" => Ok(json!({
            "frontmatter": "---\ndoc_type: architecture\ntitle: Module contract\n---",
            "invariant": "> [!IMPORTANT] INV-MODULE-RULE: Document the rule and reference [`symbol.name`](../src/module.rs).",
            "types": ["architecture", "adr", "guide", "api", "plan"],
            "purpose": "Find and read documentation via CLI, then author valid metadata, links, and invariants.",
            "steps": [
                "Run `acdd docs search <query> [--doc-type <type>] [--component <prefix>]` to find relevant sections.",
                "Run `acdd docs get <path_or_id> --detail compact` for an outline, then `--section <heading>` or default full `acdd docs get <path_or_id>` for exact content.",
                "Run `acdd docs check` / `acdd lint --categories docs` to verify links and invariants."
            ],
            "example": { "cli": "acdd docs search guide" },
            "references": ["docs/AGENTS.md", "docs/reference/cli.md"]
        })),
        "lifecycle" => Ok(json!({
            "purpose": "Advance admitted work through its active WorkflowDef (`version: 2`) and observed proof gates via CLI.",
            "authority": "The resolved WorkflowDef and `acdd claim` contract + guidance are authoritative. Gate names and transitions are workflow data, not hardcoded stages.",
            "steps": [
                "Use `acdd roadmap` for cross-spec planning, `acdd draft` to scaffold specs, and `acdd context [<node>]` to inspect budgeted gate context read-only without mutating claims.",
                "Use `acdd next` or `acdd status` to discover ready cursors, then `acdd claim <cursor> --worker <id> --worktree <path>`.",
                "Implement strictly inside admitted write scope and run `acdd verify <cursor> [--test <target>]` and `acdd exec -- <cmd>` inside the worktree.",
                "Submit via `acdd submit <cursor> --action pass|reject` (with structured `--findings` JSON on reject), and complete subtasks via `acdd subtask` with non-empty `--evidence` before receipt gates.",
                "For automated DAG execution, run `acdd run [--jobs N]` (requires role `runner:` commands; returns `WORKFLOW_RUNNER_REQUIRED` when roles use `mode: subagent` without `runner:`)."
            ],
            "runners": "Role runners receive `ACDD_RUN_ID`, `ACDD_NODE_CURSOR`, `ACDD_CLAIM_REVISION`, `ACDD_WORKER_ID`, `ACDD_AGENT_SESSION_ID`, `ACDD_WORKTREE`, `ACDD_STATE_DB`, `ACDD_CODE_DB`, and `TRACEPARENT`, with rendered ClaimResp delivered over stdin. Verification commands run sanitized without orchestrator env leakage.",
            "blackboard": "Use `acdd blackboard --action read [--topic <topic>]` or `acdd blackboard --action post --topic <topic> --author <id> --payload <text> [--node <cursor>] [--recipient-node <cursor>]` for `draft`, `notes`, `findings`, `blockers`, `decisions`, and `deferred` entries.",
            "recovery": {
                "TASK_ALREADY_CLAIMED": "Node holds an active claim by another worker/session. Resume the owning worker or pass `--force` when taking over a dead local PID (or `--steal-remote`).",
                "STALE_CLAIM_REVISION": "Re-claim or fetch the current `claim_revision` via `acdd status` / `acdd show`, then re-run `acdd verify`.",
                "TASK_PROOF_UNOBSERVED": "Run `acdd verify <cursor> --test <target>` under the active claim and current tree before submitting.",
                "TASK_CANDIDATE_MISMATCH": "Working tree drifted from an immutable claim tree or predecessor `need:` tree. Inspect drift, restore via Git or `acdd reopen <node>`, then re-verify.",
                "TASK_NOT_INTEGRATED": "Completed task deltas are missing from the run worktree. Integrate completed task branches into the run worktree (or run `acdd run`) before post-task root gates."
            },
            "example": { "cli": "acdd next" },
            "references": ["AGENTS.md", "docs/reference/tasks.md", "docs/reference/cli.md"]
        })),
        "acdd" => Ok(json!({
            "purpose": "Execute specs, plans, workflows, or ephemeral `--goal` runs under one unified WorkflowDef engine and flat `acdd` CLI.",
            "steps": [
                "Initialize with `acdd init` (selects `inherit: code | base`, writes `.acdd/workflows/default.yaml` and canonical `.gitignore`; auxiliary templates live in `skills/acdd/references/acdd-workflow-examples/`).",
                "Validate workspace config, active workflow, `DomainProvider` capabilities, and active specs with `acdd validate`.",
                "Start a run via `acdd start <spec_path>` or `acdd start --goal \"...\" [--workflow <ref>]`, then claim/verify/submit with flat CLI commands (`claim`, `verify`, `submit`, `next`, `status`, `show`, `context`, `clear`, `run`, `tool`)."
            ],
            "cli_commands": {
                "code": ["acdd query overview", "acdd query search", "acdd query inspect", "acdd query impact", "acdd query analyze", "acdd query explain", "acdd query run", "acdd lint", "acdd ast grep"],
                "docs": ["acdd docs get", "acdd docs search", "acdd docs check"],
                "spec": ["acdd validate", "acdd roadmap", "acdd draft"],
                "core": ["acdd read", "acdd guide", "acdd exec"],
                "state": ["acdd start", "acdd status", "acdd list", "acdd show", "acdd context", "acdd next", "acdd claim", "acdd verify", "acdd submit", "acdd extend-scope", "acdd reopen", "acdd sync", "acdd subtask", "acdd blackboard", "acdd clear", "acdd run"],
                "plugins": "acdd tool <domain>_<name> --args '{...}' from active DomainProviders"
            },
            "example": { "cli": "acdd status" },
            "references": ["docs/adr/0003-unified-profile-graph-and-state-machine.md", "docs/adr/0004-domain-provider-spi-and-plugin-tools.md", "docs/reference/cli.md", "docs/reference/tasks.md"],
            "blackboard_topics": {
                "draft": "Exploratory drafts cleared on container receipt.",
                "notes": "Non-obvious technical context cleared on container receipt.",
                "findings": "Review findings and verified defects.",
                "blockers": "Issues preventing active work from proceeding.",
                "decisions": "Decisions retained in the delivery receipt.",
                "deferred": "Deferred items carried over to run closure."
            },
            "review_contours": ["paths", "claims", "architecture", "concurrency", "project_isolation", "administration"],
            "commit_authority": "Follow current user authorization and repository AGENTS.md for commits, integration, and cleanup. Remote publication requires explicit user approval."
        })),
        "gates" => {
            let mut val = topic_value(root, "gates", adapter)?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "steps".into(),
                    json!([
                        "Inspect the active workflow and `acdd claim` / `acdd context` output before running commands or reviews.",
                        "Use `acdd verify <cursor> [--test <target>]` to observe `command:`, `call:`, `checks:`, and scope barriers without mutating gate state.",
                        "Submit only fresh, claim-bound observations via `acdd submit <cursor> --action pass|reject`."
                    ]),
                );
                obj.insert(
                    "example".into(),
                    json!({ "cli": "acdd verify t1.build --test tests/seam.rs::case" }),
                );
            }
            Ok(val)
        }
        "subtasks" => {
            let mut val = topic_value(root, "subtasks", adapter)?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "steps".into(),
                    json!([
                        "Declare concrete subtasks in the spec Markdown (`- [ ] <ref>: <title>`).",
                        "Update subtask status via `acdd subtask <task_ref> <subtask_ref> --status in_progress|completed|cancelled [--evidence ...]`.",
                        "Every subtask must reach `completed` or `cancelled` with non-empty `evidence` before a `receipt: true` gate passes."
                    ]),
                );
                obj.insert("example".into(), json!({ "cli": "acdd show t1" }));
            }
            Ok(val)
        }
        "adapter" => {
            let mut val = topic_value(root, "adapter", adapter)?;
            if let Some(obj) = val.as_object_mut() {
                obj.insert(
                    "modules".into(),
                    json!("Enable/disable subsystems (`code`, `docs`, `spec`, `state`, `blackboard`, `domains.<id>`). Disabling `state` physically prevents `state.sqlite` creation and state commands."),
                );
            }
            Ok(val)
        }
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
