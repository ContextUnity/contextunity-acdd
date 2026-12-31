//! Typestate read transaction for cached code-map readers: only an idle reader can begin a
//! `BEGIN DEFERRED` transaction (by value), so a second begin on one connection is unrepresentable.

use super::facade::CodeMapReader;
use crate::store::facade::codemap_handle::IndexError;
use std::ops::Deref;

/// A reader whose `BEGIN DEFERRED` read transaction is open; `end` rolls it back into an idle reader.
pub struct DeferredCodeMapTx(CodeMapReader);

impl DeferredCodeMapTx {
    fn execute(reader: &CodeMapReader, sql: &str) -> Result<(), IndexError> {
        (reader.conn().execute_batch(sql)).map_err(|err| IndexError::from_anyhow(err.into()))
    }

    /// Roll the transaction back, returning the idle reader.
    pub fn end(self) -> Result<CodeMapReader, IndexError> {
        self.0.rollback()?;
        Ok(self.0)
    }
}

impl Deref for DeferredCodeMapTx {
    type Target = CodeMapReader;

    fn deref(&self) -> &CodeMapReader {
        &self.0
    }
}

/// A cached reader at rest (`Idle`) or serving a request (`Active`); transitions consume the value.
pub enum ReaderTx {
    Idle(CodeMapReader),
    Active(DeferredCodeMapTx),
}

impl ReaderTx {
    /// Wraps a reader from `open`/`open_with_diagnostics`, which already began its transaction.
    pub fn opened(reader: CodeMapReader) -> Self {
        Self::Active(DeferredCodeMapTx(reader))
    }

    /// Wraps a reader without an open transaction (for example `open_with_overlay`).
    pub fn idle(reader: CodeMapReader) -> Self {
        Self::Idle(reader)
    }

    /// Begins the deferred transaction of an idle reader; an active reader is returned unchanged.
    pub fn activate(self) -> Result<Self, IndexError> {
        match self {
            Self::Idle(reader) => {
                DeferredCodeMapTx::execute(&reader, "BEGIN DEFERRED")?;
                Ok(Self::Active(DeferredCodeMapTx(reader)))
            }
            active => Ok(active),
        }
    }

    /// Ends the transaction of an active reader; an idle reader is returned unchanged.
    pub fn deactivate(self) -> Result<Self, IndexError> {
        match self {
            Self::Active(tx) => tx.end().map(Self::Idle),
            idle => Ok(idle),
        }
    }

    pub fn reader(&self) -> &CodeMapReader {
        match self {
            Self::Idle(reader) => reader,
            Self::Active(tx) => tx,
        }
    }
}
