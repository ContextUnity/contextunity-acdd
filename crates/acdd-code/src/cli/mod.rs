//! `clap`-owned CLI and typed provider RPC entrypoints for `[[bin]] acdd-code`.

pub mod provider;

use acdd_core::config::resolve_code_db_path;
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::ports::code_client::{CodeLintOp, CodeRequest, CodeResponse, LintSeverityWire};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "acdd-code",
    about = "ACDD code indexer, linter, and typed provider"
)]
struct Cli {
    /// Workspace root directory.
    #[arg(short = 'C', long, default_value = ".")]
    root: PathBuf,
    /// Optional code-map SQLite database path override.
    #[arg(long)]
    db: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Build `.acdd/code-map.sqlite` and emit `.acdd/codemap-metrics.json`.
    Build {
        #[arg(short, long)]
        output: Option<String>,
        /// Force a full cold rebuild, bypassing up-to-date and small-delta fast paths.
        #[arg(long)]
        full: bool,
    },
    /// Return a workspace overview payload.
    Overview {
        #[arg(long)]
        path: Option<String>,
    },
    /// Run a graph analysis mode.
    Analyze {
        mode: String,
        #[arg(default_value = "")]
        target: String,
        #[arg(long)]
        to: Option<String>,
    },
    /// Run architectural/syntax/docs lint checks.
    Lint {
        #[command(subcommand)]
        subcommand: Option<LintCommand>,
        #[arg(long, value_delimiter = ',')]
        categories: Vec<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        live_edit: Option<String>,
        #[arg(long)]
        severity: Option<String>,
    },
    /// Run a code-map query subcommand.
    Query {
        #[command(subcommand)]
        query: QueryCommand,
    },
    /// Serve one typed NDJSON `CodeRequest` over stdin and write one `CodeResponse` to stdout.
    StdioOneshot,
    /// Serve sequential typed NDJSON `CodeRequest` frames over stdio until EOF.
    StdioServe,
    /// Fast-path single NDJSON `HookProbe` request/response over stdio.
    HookProbe,
}

#[derive(Debug, Subcommand)]
enum LintCommand {
    /// Evaluate per-rule fail/pass/skip example fixtures strictly in memory.
    Eval {
        /// Filter evaluation to exact rule IDs.
        #[arg(long = "rule", alias = "rules", value_delimiter = ',')]
        rule: Option<Vec<String>>,
    },
}

#[derive(Debug, Subcommand)]
enum QueryCommand {
    /// Export the deterministic Spectrum Architecture Map (`json` or `graphml`).
    Export {
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long)]
        scope: Option<String>,
        #[arg(long)]
        seed: Option<String>,
        #[arg(long, default_value_t = 4)]
        max_depth: usize,
    },
}

/// Parses process arguments and dispatches without calling `std::process::exit`.
pub fn run_from_env() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            if err.print().is_err() {
                eprintln!("{err}");
            }
            return ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(2));
        }
    };
    let explicit_db = cli.db.is_some();
    let db = cli
        .db
        .unwrap_or_else(|| resolve_code_db_path(&cli.root, None));
    let res = match cli.command {
        Command::StdioOneshot => provider::serve_stdio(&cli.root, &db, false),
        Command::StdioServe => provider::serve_stdio_loop(&cli.root, &db),
        Command::HookProbe => provider::serve_stdio(&cli.root, &db, true),
        Command::Lint {
            subcommand: Some(LintCommand::Eval { rule }),
            ..
        } => match provider::run_lint_eval(&cli.root, &db, explicit_db, rule.as_deref()) {
            Ok((json, errors)) => match print_raw(&json) {
                Ok(()) if errors > 0 => return ExitCode::FAILURE,
                other => other,
            },
            Err(err) => {
                eprintln!("{err}");
                return ExitCode::from(u8::try_from(err.exit_code()).unwrap_or(1));
            }
        },
        Command::Query {
            query:
                QueryCommand::Export {
                    format,
                    scope,
                    seed,
                    max_depth,
                },
        } => provider::export_map(
            &cli.root,
            &db,
            &format,
            scope.as_deref(),
            seed.as_deref(),
            max_depth,
        )
        .and_then(|out| print_raw(&out)),
        cmd => {
            let req = match command_to_request(cmd) {
                Ok(req) => req,
                Err(msg) => {
                    eprintln!("{msg}");
                    return ExitCode::from(2);
                }
            };
            let resp = provider::dispatch_request(&cli.root, &db, &req);
            let is_err = matches!(resp, CodeResponse::Error { .. })
                || matches!(
                    &resp,
                    CodeResponse::Lint(s) if s.errors > 0
                )
                || matches!(
                    &resp,
                    CodeResponse::LintDetail { summary, .. } if summary.errors > 0
                );
            match print_response(&resp) {
                Ok(()) if is_err => return ExitCode::FAILURE,
                other => other,
            }
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

fn command_to_request(cmd: Command) -> Result<CodeRequest, String> {
    match cmd {
        Command::Build { output, full } => Ok(CodeRequest::Build {
            output,
            adapter_path: None,
            full,
        }),
        Command::Overview { path } => Ok(CodeRequest::Overview { path }),
        Command::Analyze { mode, target, to } => {
            let mode: AnalyzeMode = mode
                .parse()
                .map_err(|err: acdd_core::errors::AcddError| err.message)?;
            Ok(CodeRequest::Analyze { mode, target, to })
        }
        Command::Lint {
            subcommand: None,
            categories,
            path,
            live_edit,
            severity,
        } => match live_edit {
            Some(live_path) => {
                if !categories.is_empty() {
                    return Err("--categories is not supported with --live-edit".to_owned());
                }
                Ok(CodeRequest::EditPulse {
                    paths: vec![live_path],
                    git_baseline: Some("HEAD".to_owned()),
                    adapter: None,
                })
            }
            None => {
                if let Some(sev) = severity {
                    let minimum_severity = match sev.trim() {
                        "warn" => Some(LintSeverityWire::Warn),
                        "error" => Some(LintSeverityWire::Error),
                        other => {
                            return Err(format!(
                                "invalid --severity '{other}'; expected 'warn' or 'error'"
                            ));
                        }
                    };
                    Ok(CodeRequest::LintDetail {
                        lint_op: CodeLintOp::Report,
                        categories,
                        path,
                        rule_id: None,
                        allow_path: None,
                        rule_ids: Vec::new(),
                        minimum_severity,
                        diff_paths: None,
                        baseline_ref: None,
                        staged: false,
                        no_baseline: false,
                        no_cache: false,
                        limit: None,
                        offset: None,
                        generation: None,
                    })
                } else {
                    Ok(CodeRequest::Lint {
                        categories,
                        path,
                        live_edit: None,
                    })
                }
            }
        },
        Command::Lint {
            subcommand: Some(_),
            ..
        }
        | Command::Query { .. }
        | Command::StdioOneshot
        | Command::StdioServe
        | Command::HookProbe => Err("internal dispatch error".to_owned()),
    }
}

fn print_raw(output: &str) -> anyhow::Result<()> {
    use std::io::{self, Write};
    let mut stdout = io::stdout().lock();
    stdout.write_all(output.as_bytes())?;
    if !output.ends_with('\n') {
        stdout.write_all(b"\n")?;
    }
    stdout.flush()?;
    Ok(())
}

fn print_response(resp: &CodeResponse) -> anyhow::Result<()> {
    use std::io::{self, Write};
    let encoded = serde_json::to_string(resp)?;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{encoded}")?;
    stdout.flush()?;
    Ok(())
}
