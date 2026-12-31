//! Filtered stdio JSON-RPC 2.0 MCP proxy enforcing `gw.yaml` `tool_packs` allowlists.

pub mod filter;
pub mod session;

pub use session::McpProxySession;
