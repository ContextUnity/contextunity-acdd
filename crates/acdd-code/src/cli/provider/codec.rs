//! Shared paging, error-mapping, and fail-closed typed JSON decoding helpers.

use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::store::facade::codemap_handle::IndexError;
use acdd_code::store::facade::overlay::{boundary_entry, overlay_path_for_worktree};
use acdd_code::store::reader::SelectorError;
use acdd_core::config::resolve_code_db_path;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{AmbiguousCandidateView, CodeResponse, SelectorFailureView};
use acdd_core::response::{QueryOptions, ResponsePolicy};
use serde::de::DeserializeOwned;
use std::path::Path;

/// Opens a read-only [`CodeMapReader`] honoring linked-worktree composed overlays.
pub(super) fn open_reader_if_present(
    db: &Path,
    root: &Path,
) -> Result<Option<CodeMapReader>, AcddError> {
    if let Some(primary_root) = boundary_entry(root, Some(db)).map_err(storage_err)? {
        let primary_db = resolve_code_db_path(&primary_root, None);
        let overlay_path = overlay_path_for_worktree(&primary_root, root).map_err(storage_err)?;
        if overlay_path.is_file() {
            return CodeMapReader::open_with_overlay(&primary_db, &overlay_path)
                .map(Some)
                .map_err(storage_err);
        }
        if primary_db.is_file() {
            return CodeMapReader::open(&primary_db, &primary_root)
                .map(Some)
                .map_err(storage_err);
        }
        return Ok(None);
    }
    if !db.exists() {
        return Ok(None);
    }
    CodeMapReader::open(db, root).map(Some).map_err(storage_err)
}

/// Opens a required read-only [`CodeMapReader`], failing closed if no index is present.
pub(super) fn open_reader(db: &Path, root: &Path) -> Result<CodeMapReader, AcddError> {
    open_reader_if_present(db, root)?
        .ok_or_else(|| storage_err(format!("code-map index not found for '{}'", root.display())))
}

pub(super) fn paged_with_gen(
    limit: Option<usize>,
    offset: Option<usize>,
    generation: Option<&str>,
) -> Result<QueryOptions, AcddError> {
    QueryOptions::resolve(
        &ResponsePolicy::default(),
        limit,
        offset.unwrap_or(0),
        None,
        generation.map(str::to_owned),
    )
}

/// Converts a `SelectorError` wrapped in `IndexError` into a structured `CodeResponse::SelectorError`.
pub(super) fn index_err_to_response(err: IndexError) -> Result<CodeResponse, AcddError> {
    if let IndexError::Storage(ref inner) = err {
        if let Some(sel) = inner.downcast_ref::<SelectorError>() {
            return Ok(CodeResponse::SelectorError(selector_to_view(sel)));
        }
    }
    Err(storage_err(err))
}

pub(super) fn selector_to_view(sel: &SelectorError) -> SelectorFailureView {
    match sel {
        SelectorError::NotFound {
            selector,
            suggestions,
        } => SelectorFailureView::NotFound {
            selector: selector.clone(),
            suggestions: suggestions.clone(),
        },
        SelectorError::Ambiguous {
            selector,
            candidates,
        } => SelectorFailureView::Ambiguous {
            selector: selector.clone(),
            candidates: candidates
                .iter()
                .map(|c| AmbiguousCandidateView {
                    id: c.id.clone(),
                    path: c.path.clone(),
                    line: c.line,
                    qualname: c.qualname.clone(),
                    signature: c.signature.clone(),
                })
                .collect(),
        },
        SelectorError::AmbiguousPaths {
            selector,
            candidates,
        } => SelectorFailureView::AmbiguousPaths {
            selector: selector.clone(),
            candidates: candidates.clone(),
        },
        SelectorError::InvalidSyntax { selector, reason } => SelectorFailureView::InvalidSyntax {
            selector: selector.clone(),
            reason: reason.clone(),
        },
        SelectorError::DocLink { target } => SelectorFailureView::DocLink {
            target: target.clone(),
        },
    }
}

pub(super) fn storage_err(err: impl std::fmt::Display) -> AcddError {
    AcddError::new(ErrorCode::StorageError, format!("{err:#}"))
}

pub(super) fn rpc_schema_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg.into())
}

pub(super) fn decode_typed<T: DeserializeOwned>(
    raw: impl serde::Serialize,
    label: &str,
) -> Result<T, AcddError> {
    let bytes =
        serde_json::to_vec(&raw).map_err(|e| rpc_schema_err(format!("encode {label}: {e}")))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| rpc_schema_err(format!("missing/invalid canonical fields in {label}: {e}")))
}
