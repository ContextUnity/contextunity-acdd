//! Deferred read transaction scope shared by `StateReader` queries.

use super::super::row_decode::map_sql_err;
use acdd_core::errors::AcddError;
use rusqlite::Connection;

struct ReadTxGuard<'a> {
    conn: &'a Connection,
    active: bool,
}

impl Drop for ReadTxGuard<'_> {
    fn drop(&mut self) {
        if self.active && !self.conn.is_autocommit() {
            #[expect(clippy::let_underscore_must_use, reason = "Drop cannot propagate")]
            let _ = self.conn.execute_batch("ROLLBACK;");
        }
    }
}

pub(super) fn with_read_tx<T>(
    conn: &Connection,
    context: &str,
    f: impl FnOnce() -> Result<T, AcddError>,
) -> Result<T, AcddError> {
    let started = if conn.is_autocommit() {
        conn.execute_batch("BEGIN DEFERRED;")
            .map_err(|err| map_sql_err(err, context))?;
        true
    } else {
        false
    };
    let _guard = ReadTxGuard {
        conn,
        active: started,
    };
    f()
}
