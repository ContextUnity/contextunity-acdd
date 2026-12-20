//! Transient working-memory budget resolution from configuration, environment, or host memory.

use super::schema::ScannerLimits;
use crate::platform::sys::memory_budget_bytes;

fn budget_invalid_input(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}

/// Resolves the transient working-memory budget from YAML, environment, or available memory.
pub fn resolve_memory_budget_bytes(limits: &ScannerLimits) -> std::io::Result<u64> {
    if let Some(mebibytes) = limits.memory_budget_mb {
        return bytes_from_mebibytes(mebibytes);
    }
    let environment = match std::env::var("ACDD_MEMORY_BUDGET_MB") {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err(budget_invalid_input(
                "ACDD_MEMORY_BUDGET_MB must be valid UTF-8",
            ));
        }
    };
    let configured_mb = memory_budget_mb_from_sources(None, environment.as_deref())?;
    let Some(mebibytes) = configured_mb else {
        return Ok(memory_budget_bytes());
    };
    bytes_from_mebibytes(mebibytes)
}

/// Parses and validates transient memory budget from configuration or environment.
fn memory_budget_mb_from_sources(
    configured_mb: Option<u64>,
    environment_mb: Option<&str>,
) -> std::io::Result<Option<u64>> {
    match configured_mb {
        Some(value) => Ok(Some(value)),
        None => environment_mb
            .map(|value| {
                let mebibytes = value.parse::<u64>().map_err(|_| {
                    budget_invalid_input("ACDD_MEMORY_BUDGET_MB must be a positive integer")
                })?;
                if mebibytes == 0 {
                    return Err(budget_invalid_input(
                        "ACDD_MEMORY_BUDGET_MB must be a positive integer",
                    ));
                }
                Ok(mebibytes)
            })
            .transpose(),
    }
}

/// Converts mebibytes to bytes with overflow validation.
fn bytes_from_mebibytes(mebibytes: u64) -> std::io::Result<u64> {
    if mebibytes == 0 {
        return Err(budget_invalid_input(
            "memory budget must be greater than zero MiB",
        ));
    }
    mebibytes
        .checked_mul(1024 * 1024)
        .ok_or_else(|| budget_invalid_input("memory budget in MiB overflows the byte range"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_memory_budget_selection() {
        for (mib, expected) in [(50, Some(50 * 1024 * 1024)), (0, None), (u64::MAX, None)] {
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
