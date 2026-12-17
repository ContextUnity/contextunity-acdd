use super::*;
use crate::harness::{SharedReadonlyMcpHarness, WorkspaceSnapshot};
use std::sync::OnceLock;

const DOCUMENT_FILES: &[(&str, &str)] = &[
    ("main.py", "def target(): pass\ndef caller(): target()\n"),
    (
        "tests/test_main.py",
        "from main import target\ndef helper_one(): target()\ndef test_target(): helper_one()\n",
    ),
    (
        "README.md",
        "# Contract\n\nThe `target` function preserves the documented contract.\n",
    ),
];

const REFERENCE_FILES: &[(&str, &str)] = &[
    ("acdd.yaml", "roots: [src]\ndocs: [docs/reference]\n"),
    ("src/overview.py", "def code_map_overview(): pass\n"),
    (
        "src/candidates.py",
        "def shared(): return 'first'\ndef shared(): return 'second'\n",
    ),
    (
        "docs/reference/mcp-tools.md",
        "---\ntitle: MCP tools\ndoc_type: reference\n---\n# MCP tools\n## Overview one\n[`code_map_overview`](../../src/overview.py#L1)\n\n## Overview two\n[`code_map_overview`](../../src/overview.py#L1)\n\n## Overview three\n[`code_map_overview`](../../src/overview.py#L1)\n\n## Overview four\n[`code_map_overview`](../../src/overview.py#L1)\n\n## Ambiguous candidates\n[`shared`](../../src/candidates.py#L1)\n",
    ),
];

fn document_mcp() -> SharedReadonlyMcpHarness {
    static SHARED: OnceLock<WorkspaceSnapshot> = OnceLock::new();
    SharedReadonlyMcpHarness::shared(&SHARED, DOCUMENT_FILES, false)
}

fn response_text(client: &mut McpTestHarness, tool: &str, arguments: Value) -> String {
    client
        .text(tool, arguments)
        .expect("MCP tool should succeed")
}

fn reference_mcp() -> SharedReadonlyMcpHarness {
    static SHARED: OnceLock<WorkspaceSnapshot> = OnceLock::new();
    SharedReadonlyMcpHarness::shared(&SHARED, REFERENCE_FILES, false)
}

#[path = "document_responses.rs"]
mod document_responses;
#[path = "governance_responses.rs"]
mod governance_responses;
#[path = "inventory_and_adapter_progression.rs"]
mod inventory_and_adapter_progression;
#[path = "reference_identity.rs"]
mod reference_identity;
#[path = "reference_responses.rs"]
mod reference_responses;
