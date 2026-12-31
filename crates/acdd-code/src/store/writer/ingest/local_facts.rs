//! Batched `local_facts` and `statement_skeletons` row writers.

use super::super::batch::{BorrowedSqlValue, MultiValueBatch};
use crate::models::FileEntry;
use anyhow::Result;
use rusqlite::Connection;

pub(crate) struct LocalFactsBatchWriter<'conn> {
    rows: MultiValueBatch<'conn, 6, BorrowedSqlValue<'static>>,
}

impl<'conn> LocalFactsBatchWriter<'conn> {
    pub fn new(conn: &'conn Connection, replace: bool) -> Result<Self> {
        let prefix = if replace {
            "INSERT OR REPLACE INTO local_facts VALUES"
        } else {
            "INSERT INTO local_facts VALUES"
        };
        Ok(Self {
            rows: MultiValueBatch::new(conn, prefix)?,
        })
    }

    pub fn push(&mut self, file: &FileEntry, blob: Vec<u8>, generated: bool) -> Result<()> {
        self.rows.push([
            BorrowedSqlValue::OwnedText(file.path.clone()),
            BorrowedSqlValue::OwnedText(file.digest.clone()),
            BorrowedSqlValue::OwnedText(file.language.clone()),
            BorrowedSqlValue::Integer(i64::from(file.role.is_test())),
            BorrowedSqlValue::Integer(i64::from(generated)),
            BorrowedSqlValue::OwnedBlob(blob),
        ])
    }

    pub fn flush(&mut self) -> Result<()> {
        self.rows.flush()
    }
}

pub(crate) const STATEMENT_SKELETONS_INSERT: &str =
    "INSERT OR REPLACE INTO statement_skeletons VALUES";

pub(crate) struct StatementSkeletonsBatchWriter<'conn> {
    pub(in crate::store::writer) rows: MultiValueBatch<'conn, 2, BorrowedSqlValue<'static>>,
}

impl StatementSkeletonsBatchWriter<'_> {
    pub fn push(&mut self, path: &str, blob: Vec<u8>) -> Result<()> {
        self.rows.push([
            BorrowedSqlValue::OwnedText(path.to_owned()),
            BorrowedSqlValue::OwnedBlob(blob),
        ])
    }

    pub fn flush(&mut self) -> Result<()> {
        self.rows.flush()
    }
}
