//! Sandboxed execution gateway, OS keyring, Noise transport, and MCP HTTP ingress for ACDD.

pub mod channels;
pub mod cli;
pub mod config;
pub(crate) mod exec;
pub mod mcp_proxy;
pub(crate) mod sandbox;
pub mod secrets;
