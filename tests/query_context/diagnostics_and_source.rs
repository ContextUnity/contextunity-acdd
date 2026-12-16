use crate::common::mcp_harness as in_process;
#[path = "../mcp/cli.rs"]
mod in_process_cli;

use super::*;

#[path = "diagnostics_and_source/analyze_modes.rs"]
mod analyze_modes;
#[path = "diagnostics_and_source/diagnostics_and_source_preview.rs"]
mod diagnostics_and_source_preview;
#[path = "diagnostics_and_source/overview_and_pagerank.rs"]
mod overview_and_pagerank;
