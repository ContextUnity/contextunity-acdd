//! Workspace adapter configuration, scanner limits, and path resolution.

pub mod constants;
pub mod env;
pub mod epoch;
mod external_spec;
pub mod hooks;
pub mod limits;
pub mod linked;
pub mod loader;
mod memory_budget;
pub mod paths;
pub mod refs;
pub mod schema;
pub mod specs;
pub mod versions;

pub use crate::fs::confined_io::checked_child;
pub use crate::fs::workspace_paths::safe_relative;

pub use constants::{
    ACDD_CONFIG_FILE, ACDD_DIR, CLAIM_TRAILER_KEY, DEFAULT_CODE_DB, DEFAULT_RETAIN_TRACES,
    DEFAULT_STATE_DB, ENGINE_SCHEMA_VERSION, MAX_FILE_BYTES, SNAPSHOT_REF_PREFIX, WORKTREES_DIR,
};
pub use env::AcddEnv;
pub use linked::workspace_path;
pub use loader::{
    load_adapter, load_adapter_index_only, load_adapter_report, load_checkout_adapter,
    persisted_adapter_path, policy, read_policy_from_value, validate_external_spec_yaml,
};

pub use memory_budget::resolve_memory_budget_bytes;
pub use paths::{
    check_root_scope, resolve_code_db_path, resolve_custom_db_path,
    resolve_effective_state_db_path, resolve_file_path, resolve_state_db_path,
};
pub use refs::{
    parse_confined_ref, read_confined_ref_bytes, resolve_confined_ref_path,
    verify_confined_sha256_prefix,
};
pub use schema::{default_specs, ensure_not_blank, Adapter, LinkedWorkspace, SpecConfig};
