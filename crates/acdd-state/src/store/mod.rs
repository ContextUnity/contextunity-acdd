//! Portable storage backend traits, SQLite persistence, and in-memory test backend.

use acdd_core::errors::{AcddError, ErrorCode};
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

/// In-memory SQLite-backed backend for fast unit and state-machine test matrices.
#[cfg(all(feature = "store-sqlite", any(test, feature = "test-support")))]
pub(crate) mod memory;
/// Disk-backed SQLite state engine (`rusqlite` isolated strictly inside this module).
#[cfg(feature = "store-sqlite")]
pub mod sqlite;
/// Backend-agnostic `StateBackend`, `StateReader`, and `StateTx` traits.
pub mod traits;

pub(crate) use self::traits::RestoredActiveRun;
pub use self::traits::StateBackendOptions;
use self::traits::{StateBackend, StateReader};
use crate::types::RunTombstoneRecord;

/// Redacting state store URL supporting `sqlite:` paths and rejecting uncompiled schemes fail-closed.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum StateStoreUrl {
    /// Local filesystem SQLite database path.
    Sqlite(PathBuf),
    /// Non-compiled or unsupported remote store URL (credentials redacted in `Debug`/`Display`).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "fail-closed variant for uncompiled store schemes")
    )]
    Unsupported(String),
}

fn redact_url_userinfo(raw: &str) -> String {
    let Some(scheme_end) = raw.find("://") else {
        return raw.to_owned();
    };
    let rest_start = scheme_end + 3;
    let rest = &raw[rest_start..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at_pos) = authority.rfind('@') else {
        return raw.to_owned();
    };
    let mut out = String::with_capacity(raw.len());
    out.push_str(&raw[..rest_start]);
    out.push_str("***@");
    out.push_str(&rest[at_pos + 1..]);
    out
}

impl fmt::Debug for StateStoreUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(p) => f.debug_tuple("Sqlite").field(p).finish(),
            Self::Unsupported(raw) => f
                .debug_tuple("Unsupported")
                .field(&redact_url_userinfo(raw))
                .finish(),
        }
    }
}

impl fmt::Display for StateStoreUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(p) => write!(f, "sqlite:{}", p.display()),
            Self::Unsupported(raw) => f.write_str(&redact_url_userinfo(raw)),
        }
    }
}

/// Factory opening driver-agnostic [`StateBackend`] and strictly read-only [`StateReader`] handles.
pub(crate) struct StateStoreFactory;

impl StateStoreFactory {
    /// Open a read/write [`StateBackend`] using `options`, running `reconciler` if backup restore occurs.
    pub(crate) fn open_backend<F>(
        options: StateBackendOptions,
        reconciler: F,
    ) -> Result<Arc<dyn StateBackend>, AcddError>
    where
        F: FnOnce(&[RestoredActiveRun]) -> Result<Vec<RunTombstoneRecord>, AcddError>,
    {
        #[cfg(feature = "store-sqlite")]
        {
            let backend =
                self::sqlite::SqliteStateBackend::open_with_reconciler(options, reconciler)?;
            Ok(Arc::new(backend))
        }
        #[cfg(not(feature = "store-sqlite"))]
        {
            let _ = (options, reconciler);
            Err(AcddError::new(
                ErrorCode::FeatureDisabled,
                "store-sqlite feature is not compiled into acdd-state",
            ))
        }
    }

    /// Open a strictly read-only [`StateReader`] for `url` (never creates missing SQLite files).
    pub(crate) fn open_reader(url: StateStoreUrl) -> Result<Box<dyn StateReader>, AcddError> {
        match url {
            StateStoreUrl::Sqlite(path) => {
                #[cfg(feature = "store-sqlite")]
                {
                    Ok(Box::new(self::sqlite::SqliteStateReader::new(path)))
                }
                #[cfg(not(feature = "store-sqlite"))]
                {
                    let _ = path;
                    Err(AcddError::new(
                        ErrorCode::FeatureDisabled,
                        "store-sqlite feature is not compiled into acdd-state",
                    ))
                }
            }
            StateStoreUrl::Unsupported(_) => Err(AcddError::new(
                ErrorCode::FeatureDisabled,
                format!("unsupported state store URL '{url}'"),
            )),
        }
    }
}

/// Delegate all [`StateReader`] methods on `$ty` to an inner reader or `with_reader` store.
#[cfg(feature = "store-sqlite")]
macro_rules! impl_state_reader_delegate {
    (@call $self_val:expr, $self_ident:ident, direct, $target:expr, reporting :: $method:ident($($arg:expr),*)) => {{
        let $self_ident = $self_val;
        $target.$method($($arg),*)
    }};
    (@call $self_val:expr, $self_ident:ident, with_reader, $target:expr, reporting :: $method:ident($($arg:expr),*)) => {{
        let $self_ident = $self_val;
        $target.with_reader(|conn| $crate::store::sqlite::reader::reporting::$method(conn $(, $arg)*))
    }};
    (@call $self_val:expr, $self_ident:ident, direct, $target:expr, $method:ident($($arg:expr),*)) => {{
        let $self_ident = $self_val;
        $target.$method($($arg),*)
    }};
    (@call $self_val:expr, $self_ident:ident, with_reader, $target:expr, subscribe_wait($wait_target:expr)) => {{
        let $self_ident = $self_val;
        $target.subscribe_wait($wait_target)
    }};
    (@call $self_val:expr, $self_ident:ident, with_reader, $target:expr, wait_for_change($timeout:expr)) => {{
        let $self_ident = $self_val;
        $target.wait_for_change($timeout)
    }};
    (@call $self_val:expr, $self_ident:ident, with_reader, $target:expr, $method:ident($($arg:expr),*)) => {{
        let $self_ident = $self_val;
        $target.with_reader(|conn| $crate::store::sqlite::reader::$method(conn $(, $arg)*))
    }};
    ($ty:ty, |$self_ident:ident| $reader_expr:expr) => {
        $crate::store::impl_state_reader_delegate!(@impl $ty, direct, |$self_ident| $reader_expr);
    };
    ($ty:ty, with_reader |$self_ident:ident| $store_expr:expr) => {
        $crate::store::impl_state_reader_delegate!(@impl $ty, with_reader, |$self_ident| $store_expr);
    };
    (@impl $ty:ty, $mode:ident, |$self_ident:ident| $target:expr) => {
        impl $crate::store::traits::StateReader for $ty {
            fn load_task_statuses(
                &self,
            ) -> Result<Vec<(acdd_core::contracts::ids::RunId, String, $crate::types::NodeStatus)>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, load_task_statuses())
            }

            fn load_run_graph(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
            ) -> Result<Option<$crate::types::RunGraphSnapshot>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, load_run_graph(run_id))
            }

            fn load_run_graph_with_seq(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
            ) -> Result<(Option<$crate::types::RunGraphSnapshot>, u64), acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, load_run_graph_with_seq(run_id))
            }

            fn load_swarm_runtime_state(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
            ) -> Result<$crate::store::traits::SwarmRuntimeState, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, load_swarm_runtime_state(run_id))
            }

            fn list_runs(
                &self,
                req: &$crate::types::ListRunsReq,
            ) -> Result<$crate::types::ListRunsPage, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, list_runs(req))
            }

            fn resolve_active_run_by_worktree(
                &self,
                worktree: &str,
            ) -> Result<Option<$crate::types::RunRecord>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, resolve_active_run_by_worktree(worktree))
            }

            fn active_worker_claims(
                &self,
                worker_id: &acdd_core::contracts::ids::WorkerId,
            ) -> Result<Vec<$crate::types::ActiveWorkerClaim>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, active_worker_claims(worker_id))
            }

            fn load_node(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
                node_id: &str,
            ) -> Result<Option<$crate::types::GateNodeRecord>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, load_node(run_id, node_id))
            }

            fn latest_claim(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
                node_id: &str,
            ) -> Result<Option<$crate::types::GateClaimRecord>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, latest_claim(run_id, node_id))
            }

            fn latest_trace(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
                node_id: &str,
                claim_revision: u32,
            ) -> Result<Option<$crate::types::GateTraceRecord>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, latest_trace(run_id, node_id, claim_revision))
            }

            fn load_artifact(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
                node_id: &str,
                claim_revision: u32,
                kind: $crate::types::ArtifactKind,
            ) -> Result<Option<$crate::types::GateArtifactRecord>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, load_artifact(run_id, node_id, claim_revision, kind))
            }

            fn list_blackboard(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
                req: &$crate::types::BlackboardListReq,
            ) -> Result<$crate::types::BlackboardPage, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, reporting::list_blackboard(run_id, req))
            }

            fn load_tombstone(
                &self,
                run_id: &acdd_core::contracts::ids::RunId,
            ) -> Result<Option<$crate::types::RunTombstoneRecord>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, reporting::load_tombstone(run_id))
            }

            fn max_spec_number(
                &self,
                collection: &str,
                prefix: &str,
            ) -> Result<Option<u32>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, reporting::max_spec_number(collection, prefix))
            }

            fn max_spec_numbers(
                &self,
                keys: &[(String, String)],
            ) -> Result<std::collections::BTreeMap<(String, String), u32>, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, reporting::max_spec_numbers(keys))
            }

            fn observability_snapshot(
                &self,
            ) -> Result<$crate::types::ObservabilitySnapshot, acdd_core::errors::AcddError> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, reporting::observability_snapshot())
            }

            fn subscribe_wait(
                &self,
                target: $crate::store::traits::WaitTarget,
            ) -> Box<dyn $crate::store::traits::WaitHandle + Send> {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, subscribe_wait(target))
            }

            fn wait_for_change(&self, timeout: std::time::Duration) -> bool {
                $crate::store::impl_state_reader_delegate!(@call self, $self_ident, $mode, $target, wait_for_change(timeout))
            }
        }
    };
}

#[cfg(feature = "store-sqlite")]
pub(crate) use impl_state_reader_delegate;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_store_url_redacts_userinfo_and_open_reader_never_creates_missing_db() {
        let raw = "postgres://user:supersecret@db.internal:5432/acdd";
        let url = StateStoreUrl::Unsupported(raw.to_owned());
        assert!(!format!("{url}").contains("supersecret"));
        assert!(!format!("{url:?}").contains("supersecret"));
        assert_eq!(format!("{url}"), "postgres://***@db.internal:5432/acdd");
        let err = match StateStoreFactory::open_reader(url) {
            Ok(_) => panic!("unsupported scheme must fail closed"),
            Err(err) => err,
        };
        assert_eq!(err.code, ErrorCode::FeatureDisabled);
        assert!(!err.message.contains("supersecret"));

        #[cfg(feature = "store-sqlite")]
        {
            let missing = PathBuf::from("/nonexistent-acdd-store-factory/missing-state.sqlite");
            let reader = StateStoreFactory::open_reader(StateStoreUrl::Sqlite(missing.clone()))
                .expect("reader opens lazily");
            let page = reader
                .list_runs(&crate::types::ListRunsReq::default())
                .expect("read missing db");
            assert!(page.runs.is_empty());
            assert!(
                !missing.exists(),
                "open_reader must never create missing DB file"
            );
        }
    }
}
