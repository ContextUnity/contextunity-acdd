//! Salt, generation, adapter reconstruction, and identifier helpers for `cli/provider/domain/`.

use super::super::codec::storage_err;
use acdd_code::lint_contract::{load_architecture, ArchitectureConfig};
use acdd_code::reader::codemap::facade::ComposedOverlaySalt;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_core::config::Adapter;
use acdd_core::errors::AcddError;
use acdd_core::format::hash::sha256_hex;
use acdd_core::ports::code_client::EffectiveAdapterWire;
use acdd_core::response::{Detail, QueryOptions};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) use super::scope::{
    baseline_or_head, deleted_scoped_files, diff_paths_filtered, scoped_worktree_files,
};

/// Formats `execution_digest_salt` binding index generation, live digest, and snapshot overlay salt.
pub(super) fn format_salt(
    index_generation: &str,
    live_files_digest: &str,
    overlay_salt: Option<&ComposedOverlaySalt>,
) -> String {
    let mut salt =
        format!("index_generation={index_generation};live_files_digest={live_files_digest}");
    if let Some(meta) = overlay_salt {
        salt.push_str(";base_tree_oid=");
        salt.push_str(meta.base_tree_oid.as_str());
        salt.push_str(";overlay_generation=");
        salt.push_str(&meta.overlay_generation);
    }
    salt
}

/// Return the index generation token of `reader`, or `"no-index"` when absent.
pub(super) fn reader_generation(reader: Option<&CodeMapReader>) -> String {
    let Some(reader) = reader else {
        return "no-index".to_owned();
    };
    let opts = QueryOptions {
        limit: 1,
        offset: 0,
        detail: Detail::Compact,
        generation: None,
    };
    reader // allow-discard: unreadable index reports "unknown" generation
        .generation(&opts)
        .unwrap_or_else(|_| "unknown".to_owned())
}

pub(super) fn combine_hashes(hashes: &BTreeMap<String, String>) -> String {
    let raw = hashes
        .iter()
        .map(|(p, h)| format!("{p}={h}\n"))
        .collect::<String>();
    sha256_hex(raw.as_bytes())
}

pub(super) fn reconstruct_adapter(wire: &EffectiveAdapterWire) -> Adapter {
    wire.to_adapter()
}

pub(super) fn load_arch_for(
    worktree: &Path,
    adapter: &Adapter,
) -> Result<ArchitectureConfig, AcddError> {
    load_architecture(worktree, &adapter.lint_dirs).map_err(storage_err)
}

pub(super) fn contains_identifier(text: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    text.match_indices(ident).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + ident.len()..].chars().next();
        before.is_none_or(|c| !c.is_alphanumeric() && c != '_')
            && after.is_none_or(|c| !c.is_alphanumeric() && c != '_')
    })
}
