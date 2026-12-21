use crate::common::cli as in_process_cli;
use crate::common::mcp_harness as in_process;

use super::*;

#[path = "diagnostics_and_source/analyze_modes.rs"]
mod analyze_modes;
#[path = "diagnostics_and_source/analyze_score_matrix.rs"]
mod analyze_score_matrix;
#[path = "diagnostics_and_source/diagnostics_and_source_preview.rs"]
mod diagnostics_and_source_preview;
#[path = "diagnostics_and_source/overview_and_pagerank.rs"]
mod overview_and_pagerank;
#[path = "diagnostics_and_source/pre_edit_governance.rs"]
mod pre_edit_governance;
