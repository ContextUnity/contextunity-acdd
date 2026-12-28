//! Transient working-memory budget resolution from configuration, environment, or host memory.

use super::env::AcddEnv;
use super::schema::ScannerLimits;
use crate::platform::sys::{memory_budget_bytes, UNLIMITED_MEMORY_BUDGET_BYTES};

fn budget_invalid_input(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}

/// Resolves the transient working-memory budget from YAML, environment, or available memory.
pub fn resolve_memory_budget_bytes(limits: &ScannerLimits) -> std::io::Result<u64> {
    resolve_memory_budget_bytes_with_env(limits, &AcddEnv::from_process())
}

pub(crate) fn resolve_memory_budget_bytes_with_env(
    limits: &ScannerLimits,
    env: &AcddEnv,
) -> std::io::Result<u64> {
    if let Some(mebibytes) = limits.memory_budget_mb {
        return bytes_from_mebibytes(mebibytes);
    }
    let environment = match &env.memory_budget_mb {
        Some(Ok(value)) => Some(value.as_str()),
        None => None,
        Some(Err(_)) => {
            return Err(budget_invalid_input(
                "ACDD_MEMORY_BUDGET_MB must be valid UTF-8",
            ));
        }
    };
    let configured_mb = memory_budget_mb_from_sources(None, environment)?;
    let Some(mebibytes) = configured_mb else {
        return Ok(memory_budget_bytes());
    };
    bytes_from_mebibytes(mebibytes)
}

const BUDGET_RULE: &str = "must be a positive integer, or -1 for unlimited";

/// Parses and validates transient memory budget from configuration or environment.
fn memory_budget_mb_from_sources(
    configured_mb: Option<i64>,
    environment_mb: Option<&str>,
) -> std::io::Result<Option<i64>> {
    match configured_mb {
        Some(value) => Ok(Some(value)),
        None => environment_mb
            .map(|value| {
                let mebibytes = value.parse::<i64>().ok();
                mebibytes.filter(|mb| *mb > 0 || *mb == -1).ok_or_else(|| {
                    budget_invalid_input(format!("ACDD_MEMORY_BUDGET_MB {BUDGET_RULE}"))
                })
            })
            .transpose(),
    }
}

/// Converts mebibytes to bytes with overflow validation; `-1` lifts the budget.
fn bytes_from_mebibytes(mebibytes: i64) -> std::io::Result<u64> {
    if mebibytes == -1 {
        return Ok(UNLIMITED_MEMORY_BUDGET_BYTES);
    }
    u64::try_from(mebibytes)
        .ok()
        .filter(|mb| *mb > 0)
        .ok_or_else(|| budget_invalid_input(format!("memory budget in MiB {BUDGET_RULE}")))?
        .checked_mul(1024 * 1024)
        .ok_or_else(|| budget_invalid_input("memory budget in MiB overflows the byte range"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_memory_budget_selection() {
        for (mib, expected) in [
            (50, Some(50 * 1024 * 1024)),
            (-1, Some(UNLIMITED_MEMORY_BUDGET_BYTES)),
            (0, None),
            (-2, None),
            (i64::MAX, None),
        ] {
            let result = bytes_from_mebibytes(mib);
            if let Some(bytes) = expected {
                assert_eq!(result.unwrap(), bytes, "{mib} MiB");
            } else {
                assert!(result.is_err(), "{mib} MiB must be rejected");
            }
        }
        for (yaml, environment, expected) in [
            (Some(200), Some("not-a-number"), Some(Some(200))),
            (None, Some("50"), Some(Some(50))),
            (None, Some("-1"), Some(Some(-1))),
            (None, Some("-2"), None),
            (None, Some("0"), None),
            (None, Some("bad"), None),
            (None, None, Some(None)),
        ] {
            let result = memory_budget_mb_from_sources(yaml, environment);
            if let Some(budget) = expected {
                assert_eq!(
                    result.unwrap(),
                    budget,
                    "yaml={yaml:?}, env={environment:?}"
                );
            } else {
                assert!(result.is_err(), "yaml={yaml:?}, env={environment:?}");
            }
        }
    }
}
