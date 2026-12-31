use crate::store::commitments::core::table_hasher;
use anyhow::Result;
use rusqlite::{types::ValueRef, Row};
use sha2::{digest::Update, Sha256};

pub(crate) fn new_leaf_hasher(table: &str, owner: &str) -> Sha256 {
    let mut h = table_hasher(table);
    h.update(&(owner.len() as u64).to_le_bytes());
    h.update(owner.as_bytes());
    h
}

/// Formats leaf commitment key for a table and owner.
pub fn key(table: &str, owner: &str) -> String {
    format!("leaf:{}", serde_json::json!([table, owner]))
}

/// Typed leaf-value encoding appended to any digest state.
pub(crate) trait LeafEncode: Update {
    fn encode_text<S: AsRef<[u8]> + ?Sized>(&mut self, s: &S) {
        let s = s.as_ref();
        self.update(b"t");
        self.update(&(s.len() as u64).to_le_bytes());
        self.update(s);
    }

    fn encode_int(&mut self, n: i64) {
        self.update(b"i");
        self.update(&n.to_le_bytes());
    }

    fn encode_real(&mut self, value: f64) {
        self.update(b"r");
        self.update(&value.to_bits().to_le_bytes());
    }

    fn encode_blob(&mut self, value: &[u8]) {
        self.update(b"b");
        self.update(&(value.len() as u64).to_le_bytes());
        self.update(value);
    }

    fn encode_null(&mut self) {
        self.update(b"n");
    }
}

impl<H: Update> LeafEncode for H {}

pub(super) fn encode_row(hasher: &mut impl Update, row: &Row<'_>, columns: usize) -> Result<()> {
    hasher.update(&[0xff]);
    for i in 0..columns {
        match row.get_ref(i)? {
            ValueRef::Null => hasher.encode_null(),
            ValueRef::Integer(n) => hasher.encode_int(n),
            ValueRef::Real(n) => hasher.encode_real(n),
            ValueRef::Text(s) => hasher.encode_text(s),
            ValueRef::Blob(s) => hasher.encode_blob(s),
        }
    }
    Ok(())
}

/// Encodes the shared resolution-coverage row fields after the caller's row separator.
pub(crate) fn encode_coverage_fields(
    hasher: &mut impl Update,
    owner: &str,
    [line, span]: [i64; 2],
    texts: [&str; 3],
) {
    hasher.encode_text(owner);
    hasher.encode_int(line);
    hasher.encode_int(span);
    for text in texts {
        hasher.encode_text(text);
    }
}
