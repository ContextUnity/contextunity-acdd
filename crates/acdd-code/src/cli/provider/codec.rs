//! Shared paging, error-mapping, snapshot opening, and fail-closed typed JSON decoding helpers.

use acdd_code::reader::codemap::facade::ComposedOverlaySalt;
use acdd_code::reader::codemap::CodeMapReader;
use acdd_code::store::facade::codemap_handle::IndexError;
use acdd_code::store::facade::overlay::{boundary_entry, overlay_path_for_worktree};
use acdd_code::store::reader::SelectorError;
use acdd_core::config::resolve_code_db_path;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_core::ports::code_client::{AmbiguousCandidateView, CodeResponse, SelectorFailureView};
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// Validated read-only code-map snapshot carrying its generation-fenced overlay salt from the same open reader.
pub(super) struct OpenedCodeSnapshot {
    pub(super) reader: Option<CodeMapReader>,
    pub(super) overlay_salt: Option<ComposedOverlaySalt>,
}

fn open_db_err(path: &Path, err: impl std::fmt::Display) -> AcddError {
    storage_err(format!(
        "failed to open code-map database candidate '{}': {err}",
        path.display()
    ))
}

fn generation_token(reader: &CodeMapReader) -> String {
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

fn read_required_overlay_salt(
    reader: &CodeMapReader,
    overlay_path: &Path,
) -> Result<ComposedOverlaySalt, AcddError> {
    reader
        .composed_overlay_salt()
        .map_err(storage_err)?
        .ok_or_else(|| {
            storage_err(format!(
                "OVERLAY_CORRUPT: composed overlay '{}' missing composed_meta salt",
                overlay_path.display()
            ))
        })
}

fn open_overlay_snapshot(
    primary_db: &Path,
    overlay_path: &Path,
) -> Result<OpenedCodeSnapshot, AcddError> {
    let reader = CodeMapReader::open_with_overlay(primary_db, overlay_path)
        .map_err(|err| open_db_err(overlay_path, err))?;
    let overlay_salt = read_required_overlay_salt(&reader, overlay_path)?;
    Ok(OpenedCodeSnapshot {
        reader: Some(reader),
        overlay_salt: Some(overlay_salt),
    })
}

fn open_validated_primary_reader(db: &Path, root: &Path) -> Result<CodeMapReader, AcddError> {
    CodeMapReader::open(db, root).map_err(|err| open_db_err(db, err))
}

fn open_linked_snapshot(primary_root: &Path, root: &Path) -> Result<OpenedCodeSnapshot, AcddError> {
    let primary_db = resolve_code_db_path(primary_root, None);
    let overlay_path = overlay_path_for_worktree(primary_root, root).map_err(storage_err)?;
    if overlay_path.is_file() {
        return open_overlay_snapshot(&primary_db, &overlay_path);
    }
    if primary_db.is_file() {
        return Ok(OpenedCodeSnapshot {
            reader: Some(open_validated_primary_reader(&primary_db, primary_root)?),
            overlay_salt: None,
        });
    }
    Ok(OpenedCodeSnapshot {
        reader: None,
        overlay_salt: None,
    })
}

/// Opens a validated read-only snapshot honoring linked-worktree composed overlays.
pub(super) fn open_snapshot_if_present(
    db: &Path,
    root: &Path,
) -> Result<OpenedCodeSnapshot, AcddError> {
    if let Some(primary_root) = boundary_entry(root, Some(db)).map_err(storage_err)? {
        return open_linked_snapshot(&primary_root, root);
    }
    if !db.exists() {
        return Ok(OpenedCodeSnapshot {
            reader: None,
            overlay_salt: None,
        });
    }
    Ok(OpenedCodeSnapshot {
        reader: Some(open_validated_primary_reader(db, root)?),
        overlay_salt: None,
    })
}

fn read_composed_salt_if_matching(
    composed_path: &Path,
    expected: &ComposedOverlaySalt,
) -> Option<(String, ComposedOverlaySalt)> {
    // allow-discard: cold or stale composed cache falls back to overlay metadata without creating locks
    let reader = CodeMapReader::open_raw_confined_readonly(composed_path).ok()?;
    // allow-discard: unreadable or mismatched composed salt falls back to overlay metadata
    let salt = reader.composed_overlay_salt().ok()??;
    (salt == *expected).then(|| (generation_token(&reader), salt))
}

fn observe_overlay_identity_readonly(
    primary_db: &Path,
    overlay_path: &Path,
) -> Result<(String, Option<ComposedOverlaySalt>), AcddError> {
    let Some(expected_salt) =
        CodeMapReader::read_validated_overlay_salt_readonly(primary_db, overlay_path)
            .map_err(storage_err)?
    else {
        return Ok(("no-index".to_owned(), None));
    };
    let composed_path = PathBuf::from(format!("{}.composed.sqlite", overlay_path.display()));
    if composed_path.is_file() {
        if let Some((gen, salt)) = read_composed_salt_if_matching(&composed_path, &expected_salt) {
            return Ok((gen, Some(salt)));
        }
    }
    let fallback_gen = format!("overlay:{}", expected_salt.overlay_generation);
    Ok((fallback_gen, Some(expected_salt)))
}

fn observe_primary_identity_readonly(
    db: &Path,
    root: &Path,
) -> Result<(String, Option<ComposedOverlaySalt>), AcddError> {
    if !db.is_file() {
        return Ok(("no-index".to_owned(), None));
    }
    let reader = CodeMapReader::open(db, root).map_err(|err| open_db_err(db, err))?;
    Ok((generation_token(&reader), None))
}

/// Strictly read-only snapshot identity probe that never creates `.composed.sqlite` or `.composed.sqlite.lock`.
pub(super) fn observe_snapshot_identity_readonly(
    db: &Path,
    root: &Path,
) -> Result<(String, Option<ComposedOverlaySalt>), AcddError> {
    if let Some(primary_root) = boundary_entry(root, Some(db)).map_err(storage_err)? {
        let primary_db = resolve_code_db_path(&primary_root, None);
        let overlay_path = overlay_path_for_worktree(&primary_root, root).map_err(storage_err)?;
        if overlay_path.is_file() {
            return observe_overlay_identity_readonly(&primary_db, &overlay_path);
        }
        return observe_primary_identity_readonly(&primary_db, &primary_root);
    }
    observe_primary_identity_readonly(db, root)
}

/// Read-only snapshot opener for context lenses: falls back to `workspace_root`'s index for cold non-git dirs.
pub(super) fn open_context_snapshot_if_present(
    db: &Path,
    worktree: &Path,
    workspace_root: &Path,
) -> Result<OpenedCodeSnapshot, AcddError> {
    let snap = open_snapshot_if_present(db, worktree)?;
    if snap.reader.is_some() {
        return Ok(snap);
    }
    if canonicalize_macos_var(worktree) != canonicalize_macos_var(workspace_root)
        && boundary_entry(worktree, Some(db))
            .map_err(storage_err)?
            .is_none()
    {
        let root_db = resolve_code_db_path(workspace_root, None);
        if root_db.is_file() {
            let reader = CodeMapReader::open(&root_db, workspace_root)
                .map_err(|err| open_db_err(&root_db, err))?;
            return Ok(OpenedCodeSnapshot {
                reader: Some(reader),
                overlay_salt: None,
            });
        }
    }
    Ok(snap)
}

/// Opens a required read-only [`CodeMapReader`], failing closed if no index is present.
pub(super) fn open_reader(db: &Path, root: &Path) -> Result<CodeMapReader, AcddError> {
    open_snapshot_if_present(db, root)?
        .reader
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

fn selector_to_view(sel: &SelectorError) -> SelectorFailureView {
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
    let msg = err.to_string();
    let code = if msg.contains("FEATURE_DISABLED:") {
        ErrorCode::FeatureDisabled
    } else {
        ErrorCode::StorageError
    };
    AcddError::new(code, msg)
}

pub(super) fn rpc_schema_err(msg: impl Into<String>) -> AcddError {
    AcddError::new(ErrorCode::WorkflowSchemaInvalid, msg.into())
}

/// Re-decodes a canonical `Serialize` payload into a typed wire DTO, failing closed on missing or invalid fields.
pub(super) fn decode_typed<T: DeserializeOwned>(
    raw: impl serde::Serialize,
    label: &str,
) -> Result<T, AcddError> {
    let bytes =
        serde_json::to_vec(&raw).map_err(|e| rpc_schema_err(format!("encode {label}: {e}")))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| rpc_schema_err(format!("missing/invalid canonical fields in {label}: {e}")))
}
