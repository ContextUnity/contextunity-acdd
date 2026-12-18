//! Confined UTF-8 reads for spec discovery.

use acdd_core::errors::{AcddError, ErrorCode, DIAG_SPEC_CONFINEMENT};
use acdd_core::fs::confined_io::{is_symlink_error, open_confined};
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

/// Read a confined file inside `root` as UTF-8.
pub fn read_confined_utf8(root: &Path, relpath: &str) -> Result<String, AcddError> {
    let mut file =
        open_confined(root, Path::new(relpath), OpenOptions::new().read(true)).map_err(|err| {
            let error = AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("failed to read confined file '{relpath}': {err}"),
            );
            if is_symlink_error(&err) {
                error.with_diag_code(DIAG_SPEC_CONFINEMENT)
            } else {
                error
            }
        })?;
    let mut buf = String::new();
    file.read_to_string(&mut buf).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!("failed to decode UTF-8 in '{relpath}': {err}"),
        )
    })?;
    Ok(buf)
}
