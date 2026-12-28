//! Code-graph, documentation, AST, and search CLI argument definitions.

use clap::{Args, Subcommand};
use std::path::Path;

/// Arguments of `acdd search`.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI search flags"
)]
#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Search query or symbol pattern (`*` lists all in scope).
    pub pattern: String,
    /// Search scope (`all`, `code`, `docs`, `rules`, or `config`).
    #[arg(long, default_value = "all")]
    pub scope: String,
    /// Optional node kind filter (for example `function`, `struct`, `class`).
    #[arg(long)]
    pub kind: Option<String>,
    /// Optional symbol classification filter (`production`, `test`, or `documentation`).
    #[arg(long)]
    pub classification: Option<String>,
    /// Optional workspace-relative file, directory prefix, or docs component filter.
    #[arg(long, alias = "file-path")]
    pub path: Option<String>,
    /// Maximum number of matches per bucket to return.
    #[arg(long, default_value_t = 100)]
    pub limit: usize,
    /// Require exact symbol name match.
    #[arg(long)]
    pub exact: bool,
    /// Include documentation nodes in code search results.
    #[arg(long)]
    pub include_docs: bool,
    /// Include matched symbol source previews.
    #[arg(long)]
    pub include_preview: bool,
    /// Optional documentation type filter for docs scope.
    #[arg(long)]
    pub doc_type: Option<String>,
    /// Include matching section excerpts in docs scope.
    #[arg(long)]
    pub include_excerpt: bool,
}

#[derive(Subcommand, Debug)]
/// Subcommands for querying the indexed code graph and reading SQL/traversal outputs.
pub enum QueryCommand {
    /// Summarize codebase counts, components, languages, and coverage.
    Overview {
        /// Comma-separated overview aspects.
        #[arg(long, value_delimiter = ',')]
        aspects: Option<Vec<String>>,
        /// Maximum items per aspect.
        #[arg(long, default_value_t = 100)]
        limit: usize,
        /// Number of items to skip.
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Generation from the previous page.
        #[arg(long)]
        generation: Option<String>,
    },
    /// Inspect a symbol's metadata, docs, resolution coverage, and optional source preview.
    Inspect {
        /// Symbol ID, name, `path:name`, `path:line`, or `path#Lline` selector.
        selector: String,
        /// Restrict selector resolution to a workspace-relative file or directory.
        #[arg(long)]
        path: Option<String>,
        #[arg(long,default_value_t=true,action=clap::ArgAction::Set,num_args=0..=1,default_missing_value="true")]
        /// Include linked documentation sections.
        show_doc: bool,
        #[arg(long)]
        /// Include a bounded verified source preview.
        show_source: bool,
        #[arg(long, default_value_t = 0)]
        /// Source body offset returned by the prior preview.
        source_offset: usize,
        #[arg(long)]
        /// Generation returned by the prior source preview.
        generation: Option<String>,
    },
    /// Full-text and name-ranked symbol search across the indexed graph.
    Search {
        /// Symbol name, qualified name, or full-text search pattern (`*` lists all in scope).
        pattern: String,
        #[arg(long)]
        /// Optional node kind filter (for example `function`, `struct`, `class`).
        kind: Option<String>,
        #[arg(long)]
        /// Optional symbol classification filter (`production`, `test`, or `documentation`).
        classification: Option<String>,
        #[arg(long, alias = "file-path")]
        /// Optional workspace-relative file or directory prefix scope.
        path: Option<String>,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of matching symbols to return.
        limit: usize,
    },
    /// Discover tests covering or called by a target symbol.
    Tests {
        /// Target symbol ID, name, or `path:symbol` selector.
        selector: String,
        /// Restrict selector resolution to a workspace-relative file or directory.
        #[arg(long)]
        path: Option<String>,
        #[arg(long, default_value = "inbound")]
        /// Traversal direction (`inbound` callers/tests or `outbound` callees).
        direction: String,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of test entries to return.
        limit: usize,
    },
    /// Trace callers, callees, or Git-change blast radius across the dependency graph.
    Impact {
        /// Optional exact symbol selector; provide this or --changes.
        selector: Option<String>,
        #[arg(long)]
        /// Git change view: staged, unstaged, or head.
        changes: Option<String>,
        /// Restrict selector resolution to a workspace-relative file or directory.
        #[arg(long)]
        path: Option<String>,
        #[arg(long, default_value_t = 1)]
        /// Maximum impact depth; defaults to one edge.
        depth: u32,
        #[arg(long, default_value_t = 100)]
        /// Maximum result page size (1..=100).
        limit: usize,
        #[arg(long, default_value_t = 0)]
        /// Result page offset.
        offset: usize,
        #[arg(long)]
        /// Continuation generation from the preceding result page.
        generation: Option<String>,
    },
    /// Inspect incoming/outgoing edges and trait/inheritance relations for a symbol.
    Explain {
        /// Symbol ID, name, `path:name`, or `path:line` selector.
        selector: String,
        /// Restrict selector resolution to a workspace-relative file or directory.
        #[arg(long)]
        path: Option<String>,
    },
    /// Prove whether a symbol has remaining callers, tests, or references before deletion.
    Remove {
        /// Symbol ID, name, `path:name`, or `path:line` selector.
        selector: String,
        /// Restrict selector resolution to a workspace-relative file or directory.
        #[arg(long)]
        path: Option<String>,
    },
    /// Analyze diagnostics, hotspots, boundary, path, entrypoints, diff_impact, cochange, file_domains, score, or worktree_diff.
    Analyze {
        #[arg(default_value = "")]
        /// Workspace-relative file or directory scope (empty analyzes the whole workspace).
        target: String,
        /// Analysis mode: summary (default), hotspots, boundary, path, entrypoints, diff_impact, cochange, file_domains, score, or worktree_diff.
        #[arg(long)]
        mode: Option<String>,
        /// Destination symbol selector for `--mode path`.
        #[arg(long)]
        to: Option<String>,
        /// Optional Git base ref for `--mode diff_impact` or `--mode cochange`.
        #[arg(long)]
        base: Option<String>,
        /// Compute cross-module and cross-symbol dependency cycles (`--mode summary`).
        #[arg(long)]
        include_cycles: Option<bool>,
        /// Read stored syntax diagnostics only (`--mode summary`).
        #[arg(long, default_value_t = false)]
        lint: bool,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of items per result page (1..=100).
        limit: usize,
        #[arg(long, default_value_t = 0)]
        /// Result page offset.
        offset: usize,
        #[arg(long)]
        /// Continuation generation from the preceding result page.
        generation: Option<String>,
    },
    /// Execute a read-only SELECT/WITH SQL statement against the code graph.
    Sql {
        /// Read-only SELECT or WITH SQL statement.
        sql: String,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of result rows to return.
        limit: usize,
    },
    /// Execute a named graph query (`tests`, `prove_removal`, `slice`, `duplicates`, `dead_tails`, etc.) or SQL query.
    Run {
        /// The operation value ('sql', 'tests', 'prove_removal', 'untested', 'implementations', 'slice', 'unwired', 'duplicates', 'dead_tails', or a direct SELECT/WITH statement).
        operation: String,
        /// Optional symbol/path selector or SQL query when `operation == "sql"`.
        selector: Option<String>,
        /// Restrict selector resolution to a workspace-relative file or directory.
        #[arg(long)]
        path: Option<String>,
        #[arg(long, default_value_t = 2)]
        /// Maximum graph depth for generic query operations; impact defaults to two.
        depth: u32,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of items per result page (1..=100).
        limit: usize,
        #[arg(long, default_value_t = 0)]
        /// Result page offset.
        offset: usize,
        #[arg(long)]
        /// Continuation generation from the preceding result page.
        generation: Option<String>,
        #[arg(long)]
        /// Deduplication level: 'symbol' (functions/methods) or 'file' (identical files).
        level: Option<String>,
        #[arg(long)]
        /// Minimum line count for duplicates detection (defaults to engine default: 5).
        min_lines: Option<usize>,
    },
}

#[derive(Subcommand, Debug)]
/// Subcommands for validating, searching, and reading workspace Markdown documentation.
pub enum DocsCommand {
    /// Check Markdown links and anchors in the workspace.
    Check,
    /// Search indexed Markdown sections by terms, document type, or component.
    Search {
        /// Search query terms over indexed documentation titles and bodies.
        query: String,
        #[arg(long)]
        /// Filter results by frontmatter `doc_type` (for example `architecture`, `adr`, `reference`).
        doc_type: Option<String>,
        #[arg(long)]
        /// Restrict results to a component or documentation directory prefix.
        component: Option<String>,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of matching sections to return.
        limit: usize,
    },
    /// Read a document outline or a specific section from an indexed Markdown file.
    Get {
        /// Indexed document path or document section ID.
        path_or_id: String,
        #[arg(long)]
        /// Optional exact section heading to return; omit for full document (or `--detail compact` for heading outline).
        section: Option<String>,
        #[arg(long)]
        /// Response detail (`full` default, or `compact` for heading outline only).
        detail: Option<String>,
        #[arg(long)]
        /// Include ambiguous documentary symbol reference candidates.
        include_candidates: bool,
    },
}

#[derive(Subcommand, Debug)]
/// Subcommands for structural tree-sitter AST pattern search.
pub enum AstCommand {
    /// Search workspace files with a structural tree-sitter AST pattern.
    Grep {
        /// Tree-sitter AST pattern using `$METAVAR` placeholders.
        pattern: String,
        #[arg(long = "lang", alias = "language")]
        /// Optional language filter (inferred from --path or pattern grammar when omitted).
        language: Option<String>,
        #[arg(long)]
        /// Optional workspace-relative file or directory scope.
        path: Option<String>,
        #[arg(long, default_value_t = 100)]
        /// Maximum number of AST pattern matches to return.
        limit: usize,
    },
}

/// Shift a relative non-directory first positional argument on `delta` into `modified_files`.
pub(crate) fn adjust_delta_positional_arg(
    effective_root: Option<&Path>,
    workspace_root: &mut Option<std::path::PathBuf>,
    modified_files: &mut Vec<std::path::PathBuf>,
) {
    let (Some(root_arg), Some(first)) = (effective_root, workspace_root.as_ref()) else {
        return;
    };
    let is_explicit_dir = first == std::path::Path::new(".")
        || first == std::path::Path::new("..")
        || first.is_dir()
        || root_arg.join(first).is_dir();
    if first.is_relative() && !is_explicit_dir {
        if let Some(file) = workspace_root.take() {
            modified_files.insert(0, file);
        }
    }
}
