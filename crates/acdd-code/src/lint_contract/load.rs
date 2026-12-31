//! Loading of the `.acdd/lint` files of a workspace into one `ArchitectureConfig`.

use crate::lint_contract::allow::LINT_ALLOW_FILE_NAME;
use crate::lint_contract::architecture::ArchitectureConfig;
use crate::lint_contract::lint_file::architecture_from_lint_yaml;
use acdd_core::config::constants::DEFAULT_LINT_DIR;
use acdd_core::config::refs::collect_confined_yaml_files;
use acdd_core::errors::{AcddError, ErrorCode};
use std::path::Path;

/// Load and merge the lint files under the adapter's `lint_dirs` of workspace `root`; the allow baseline
/// is not a lint file. A missing default directory is tolerated, a missing configured one is an error.
pub fn load_architecture(
    root: &Path,
    lint_dirs: &[String],
) -> Result<ArchitectureConfig, AcddError> {
    let default_dirs = [DEFAULT_LINT_DIR.to_owned()];
    let root = acdd_core::fs::canonicalize_path(root)
        .map_err(|err| AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.to_string()))?;
    let files = collect_confined_yaml_files(
        &root,
        (lint_dirs != default_dirs).then_some(lint_dirs),
        &default_dirs,
        ErrorCode::WorkflowSchemaInvalid,
        "lint",
    )?;
    let mut sources = Vec::new();
    for file in files.iter().filter(|file| {
        Path::new(&file.rel_path)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(LINT_ALLOW_FILE_NAME)
    }) {
        let yaml = std::str::from_utf8(&file.bytes).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("lint file '{}' is not valid UTF-8: {err}", file.rel_path),
            )
        })?;
        sources.push((file.rel_path.as_str(), yaml));
    }
    architecture_from_lint_yaml(&sources)
}
