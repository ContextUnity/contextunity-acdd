//! Core SQLite lattice wrapper handles (`SqliteLattice`, `OwnedSqliteLattice`).

use super::super::view::SQL_IN_CHUNK_SIZE;
use anyhow::Result;
use rusqlite::Connection;

/// Thin read-only wrapper exposing [`super::super::LatticeView`] over a borrowed SQLite [`Connection`].
#[derive(Clone, Copy)]
pub struct SqliteLattice<'a>(pub &'a Connection);

impl SqliteLattice<'_> {
    /// Runs `query_chunk` over `ids` in batches of at most [`SQL_IN_CHUNK_SIZE`] bind variables.
    pub fn for_each_id_chunk(
        ids: &[i64],
        mut query_chunk: impl FnMut(&[i64], &str) -> Result<()>,
    ) -> Result<()> {
        for chunk in ids.chunks(SQL_IN_CHUNK_SIZE) {
            if chunk.is_empty() {
                continue;
            }
            let placeholders = std::iter::repeat_n("?", chunk.len())
                .collect::<Vec<_>>()
                .join(",");
            query_chunk(chunk, &placeholders)?;
        }
        Ok(())
    }
}

/// Owned read-only SQLite lattice handle (used for pinned parallel worker lanes and tests).
pub struct OwnedSqliteLattice(pub(crate) Connection);

impl OwnedSqliteLattice {
    /// Opens a confined read-only SQLite lattice handle without pinning a generation.
    pub fn open_readonly(db: &std::path::Path) -> Result<Self> {
        Ok(Self(
            crate::store::reader::open::open_raw_confined_readonly(db)?,
        ))
    }

    /// Opens a read-only SQLite connection pinned at `generation` with a deferred read transaction.
    pub fn open_pinned(db: &std::path::Path, generation: &str) -> Option<Self> {
        use crate::store::commitments::{read_metadata, MetadataKey};
        let conn = crate::store::reader::open::open_raw_confined_readonly(db).ok()?; // allow-discard: pinned reader falls back to primary conn
        conn.execute_batch("PRAGMA mmap_size=268435456; BEGIN DEFERRED")
            .ok()?;
        let current = read_metadata(&conn, MetadataKey::OutputRoot).ok()?; // allow-discard: missing metadata falls back to primary conn
        (current == generation).then_some(Self(conn))
    }
}
