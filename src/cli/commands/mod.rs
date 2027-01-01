//! Command-family CLI definitions re-exported through one cohesive surface.

pub(crate) mod code;
pub(crate) mod delegate;
pub(crate) mod present;
pub(crate) mod state;

pub(crate) use code::{
    adjust_delta_positional_arg, AstCommand, DocsCommand, QueryCommand, SearchArgs,
};
pub(crate) use delegate::DelegateCommand;
pub(crate) use state::{StateCommand, SwarmCommand};

use super::lint::LintArgs;
use crate::format::{self, OperationKind, OutputFormat};
use acdd_core::subsystems::{PresentationKey, ToolId};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "acdd",
    version,
    about = "Native code graph, documentation engine, unified state engine, MCP server and CLI"
)]
/// Top-level CLI parser.
pub struct Cli {
    #[arg(short = 'C', long, global = true, env = "ACDD_WORKSPACE_ROOT")]
    /// Optional workspace root or worktree override (also falls back to `ACDD_WORKTREE`).
    pub root: Option<PathBuf>,
    #[arg(long, global = true, env = "ACDD_DB")]
    /// Optional code-map SQLite database path override.
    pub db: Option<PathBuf>,
    #[arg(long, global = true, env = "ACDD_STATE_DB")]
    /// Optional state SQLite database path override.
    pub state_db: Option<PathBuf>,
    #[arg(long, global = true, env = "ACDD_CONFIG")]
    /// Explicit root-confined ACDD configuration file.
    pub config: Option<PathBuf>,
    #[arg(long, global = true, env = "ACDD_WORKFLOW")]
    /// Explicit workflow reference or root-confined workflow path.
    pub workflow: Option<PathBuf>,
    #[arg(long, global = true, value_enum, default_value = "markdown")]
    /// Output format: markdown (default) or json.
    pub format: CliOutputFormat,
    #[command(subcommand)]
    /// Selected subcommand (defaults to `serve` when omitted).
    pub command: Option<Command>,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
/// Output representation selected for command results.
pub enum CliOutputFormat {
    #[default]
    /// Human-readable Markdown, selected when `--format` is omitted.
    Markdown,
    /// JSON for callers that parse stdout.
    Json,
}

impl From<CliOutputFormat> for OutputFormat {
    fn from(value: CliOutputFormat) -> Self {
        match value {
            CliOutputFormat::Markdown => Self::Markdown,
            CliOutputFormat::Json => Self::Json,
        }
    }
}

/// ANSI color policy override moved to `state::CliColorMode`.
#[derive(Subcommand, Debug)]
/// Flat CLI subcommand surface composed from cohesive command families.
pub enum Command {
    /// State, workflow, gate, snapshot, roadmap, and blackboard commands.
    #[command(flatten)]
    State(StateCommand),
    /// Delegate subcommands to sibling binaries (`acdd-cas`, `acdd-gw`, `acdd-ui`).
    #[command(flatten)]
    Delegate(DelegateCommand),
    /// Initialize `acdd.yaml`, `.acdd/workflows/default.yaml`, and canonical `.gitignore` rules.
    Init {
        /// Overwrite existing `acdd.yaml` and `.acdd/workflows/default.yaml`.
        #[arg(long, conflicts_with = "hooks")]
        force: bool,
        /// Merge `PreToolUse` and `PostToolUse` ACDD hooks into harness hook configs instead of initializing the
        /// workspace (idempotent; harnesses without a project JSON hook file print a copyable snippet).
        #[arg(long, value_enum, value_name = "HARNESS")]
        hooks: Option<crate::cli::hooks::HooksTarget>,
        /// `--mode` of the registered pre-tool hook (`block` or `advisory`; default: `hooks.mode`).
        #[arg(long, requires = "hooks", value_parser = |raw: &str| serde_json::from_value::<acdd_core::config::hooks::HookMode>(raw.into()).map_err(|err| err.to_string()))]
        mode: Option<acdd_core::config::hooks::HookMode>,
        /// Print the planned hook changes without writing files.
        #[arg(long, requires = "hooks")]
        dry_run: bool,
    },
    /// Read text, symbols, outlines, or Git changes through the layered reader.
    Read {
        /// Workspace-relative file, or symbol selector with --mode snippet (optional when --selector or --path is provided).
        path: Option<String>,
        /// Optional workspace-relative file or directory path (alternative to positional <PATH>).
        #[arg(long = "path", alias = "file-path", conflicts_with = "path")]
        path_flag: Option<String>,
        /// auto, lines, raw, search, delta, snippet, or outline.
        #[arg(long, default_value = "auto")]
        mode: String,
        /// Indexed symbol selector, optionally confined by path.
        #[arg(long)]
        selector: Option<String>,
        /// One-based first line.
        #[arg(long)]
        start_line: Option<usize>,
        /// Maximum number of text lines.
        #[arg(long)]
        line_count: Option<usize>,
        /// Search pattern.
        #[arg(long, alias = "query")]
        pattern: Option<String>,
        /// Interpret pattern as a regular expression.
        #[arg(long)]
        regex: bool,
        /// Search context lines on each side.
        #[arg(long)]
        context: Option<usize>,
        /// Git baseline revision.
        #[arg(long)]
        baseline: Option<String>,
        /// Include Hints footer with follow-up suggestions.
        #[arg(long)]
        include_hints: bool,
        /// Symbol source page offset.
        #[arg(long, default_value_t = 0)]
        source_offset: usize,
        /// Previous source page generation.
        #[arg(long)]
        generation: Option<String>,
        /// Smaller symbol body limit.
        #[arg(long)]
        max_body_lines: Option<usize>,
        /// Symbol leading context lines.
        #[arg(long)]
        leading_lines: Option<usize>,
        /// Response detail (`compact` default <= 20 KiB inline, or `full`).
        #[arg(long)]
        detail: Option<String>,
    },
    /// Validate `acdd.yaml`, `.acdd/workflows/default.yaml`, `DomainProvider` capabilities, and specs fail-closed.
    Validate {
        /// Optional workspace-relative file; when omitted, validates the full workspace.
        path: Option<PathBuf>,
    },
    /// Serve the MCP stdio server.
    Serve,
    /// Reload running MCP servers owned by this user.
    Reload,
    /// Build or rebuild `.acdd/code-map.sqlite`.
    Build {
        /// Workspace root to index (defaults to `--root` or current directory).
        workspace_root: Option<PathBuf>,
        #[arg(long)]
        /// Optional output database path.
        output: Option<PathBuf>,
        #[arg(long)]
        /// Optional adapter config path.
        adapter: Option<PathBuf>,
        #[arg(long)]
        /// Emit per-phase build diagnostics.
        verbose: bool,
        #[arg(long)]
        /// Force a full cold rebuild, bypassing up-to-date and small-delta fast paths.
        full: bool,
    },
    /// Scan workspace files without writing the code-map database.
    Scan {
        /// Workspace root to scan (defaults to `--root` or current directory).
        workspace_root: Option<PathBuf>,
        #[arg(long)]
        /// Optional adapter config path.
        adapter: Option<PathBuf>,
        #[arg(long)]
        /// Pretty-print JSON output.
        pretty: bool,
    },
    /// Incrementally update `.acdd/code-map.sqlite` for modified files.
    Delta {
        /// Workspace root whose index should be refreshed (defaults to `--root`).
        workspace_root: Option<PathBuf>,
        /// Modified workspace-relative files.
        modified_files: Vec<PathBuf>,
        #[arg(long = "modified", value_name = "FILE")]
        /// Additional modified files.
        modified: Vec<PathBuf>,
    },
    /// Query the indexed code graph.
    Query {
        #[command(subcommand)]
        /// Selected query operation.
        command: QueryCommand,
    },
    /// Check or query indexed documentation.
    Docs {
        #[command(subcommand)]
        /// Selected docs operation.
        command: DocsCommand,
    },
    /// Run structural AST pattern searches.
    Ast {
        #[command(subcommand)]
        /// Selected AST operation.
        command: AstCommand,
    },
    /// Unified federated search across code symbols, indexed docs, rules (`ARCH-*`/`INV-*`), and config.
    Search(SearchArgs),
    /// Run unified architectural, graph hygiene, syntax, and documentation lint rules.
    #[command(args_conflicts_with_subcommands = true)]
    Lint(LintArgs),
    /// Compute the deterministic 7-axis Architecture Cleanliness / AI-Slop Index scorecard.
    Score(crate::cli::score::ScoreArgs),
    /// Evaluate harness tool-call hooks (`pre-tool`) without writing any state.
    Hook(crate::cli::hooks::HookArgs),
    /// Display built-in ACDD guidance topics (`init | adapter | docs | acdd | query | ast | lint | validate | lifecycle | gates | subtasks | code`).
    Guide {
        /// Topic name (defaults to `query`).
        #[arg(default_value = "query")]
        topic: String,
        #[arg(long)]
        /// Force overwrite when `topic == "init"`.
        force: bool,
        #[arg(long)]
        /// Emit MCP-tool guidance matching `acdd_guide` instead of the default CLI-focused guide.
        mcp: bool,
    },
    /// Execute a command inside the resolved active run or worktree checkout.
    Exec {
        /// Optional active run ID or name selector.
        #[arg(long, env = "ACDD_RUN")]
        run: Option<String>,
        /// Optional worker identity whose active claimed gate selects the target worktree.
        #[arg(long, alias = "worker-id")]
        worker: Option<String>,
        /// Program and arguments to execute (pass after `--`).
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
}

pub(crate) fn command_presentation(
    command: &Command,
) -> (OperationKind, &'static str, Option<bool>) {
    use PresentationKey as P;
    use ToolId as T;
    match command {
        Command::Init { .. } => (OperationKind::General, P::Init.as_str(), None),
        Command::State(state_cmd) => state::presentation(state_cmd),
        Command::Delegate(_) => (OperationKind::General, "delegate result", None),
        Command::Read { .. } => (OperationKind::Navigation, T::AcddRead.as_str(), None),
        Command::Guide { mcp, .. } => (OperationKind::Guide, present::guide_title(*mcp), None),
        Command::Ast { .. } => (OperationKind::Navigation, T::AstGrepSearch.as_str(), None),
        Command::Search(_) => (OperationKind::Navigation, T::AcddSearch.as_str(), None),
        Command::Lint(_) => (OperationKind::Navigation, T::CodeMapLint.as_str(), None),
        Command::Score(_) => (OperationKind::Navigation, T::CodeMapAnalyze.as_str(), None),
        Command::Query {
            command: QueryCommand::Sql { .. },
        } => (OperationKind::Sql, T::CodeMapQuery.as_str(), None),
        Command::Query { command } => match command {
            QueryCommand::Run { .. } => (OperationKind::Navigation, T::CodeMapQuery.as_str(), None),
            QueryCommand::Analyze { .. } => {
                (OperationKind::Navigation, T::CodeMapAnalyze.as_str(), None)
            }
            QueryCommand::Overview { .. } => {
                (OperationKind::Navigation, T::CodeMapOverview.as_str(), None)
            }
            QueryCommand::Inspect { .. } => (
                OperationKind::Navigation,
                T::CodeMapInspect.as_str(),
                Some(false),
            ),
            QueryCommand::Search { .. } => (OperationKind::Navigation, P::Search.as_str(), None),
            QueryCommand::Tests { .. } => (OperationKind::Navigation, P::Tests.as_str(), None),
            QueryCommand::Impact { .. } => {
                (OperationKind::Navigation, T::CodeMapImpact.as_str(), None)
            }
            QueryCommand::Explain { .. } => (
                OperationKind::Navigation,
                T::CodeMapExplain.as_str(),
                Some(true),
            ),
            QueryCommand::Remove { .. } => {
                (OperationKind::Navigation, P::ProveRemoval.as_str(), None)
            }
            QueryCommand::Sql { .. } => unreachable!(),
        },
        Command::Docs { command } => match command {
            DocsCommand::Check => (OperationKind::General, "docs check", None),
            DocsCommand::Search { .. } => (OperationKind::Navigation, P::SearchDocs.as_str(), None),
            DocsCommand::Get { .. } => (OperationKind::Navigation, T::GetDoc.as_str(), None),
        },
        Command::Build { .. } => (OperationKind::General, "build result", None),
        Command::Scan { .. } => (OperationKind::General, "scan result", None),
        Command::Delta { .. } => (OperationKind::General, "delta result", None),
        Command::Validate { .. } => (OperationKind::Task, "validate result", None),
        Command::Reload => (OperationKind::General, "reload result", None),
        Command::Hook(_) => (OperationKind::General, "hook result", None),
        Command::Serve => (OperationKind::General, "server", None),
        Command::Exec { .. } => (OperationKind::Task, P::Exec.as_str(), None),
    }
}

pub(crate) fn command_discovery(command: &Command) -> Option<format::DiscoveryKind> {
    match command {
        Command::Ast { .. } => Some(format::DiscoveryKind::Ast),
        Command::Search(_) => Some(format::DiscoveryKind::Search),
        Command::Query { command } => match command {
            QueryCommand::Overview { .. } => Some(format::DiscoveryKind::Overview),
            QueryCommand::Inspect { .. } => Some(format::DiscoveryKind::Inspect),
            QueryCommand::Run { operation, .. } if operation.trim() == "inspect" => {
                Some(format::DiscoveryKind::Inspect)
            }
            QueryCommand::Search { .. } => Some(format::DiscoveryKind::Search),
            _ => None,
        },
        _ => None,
    }
}
