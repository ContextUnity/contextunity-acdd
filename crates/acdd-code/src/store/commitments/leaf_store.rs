use super::leaf_encoding::key;
use super::metadata::MetadataKey;
use crate::store::commitments::core::compute_merkle_root;
use crate::store::writer::dictionary::PathDictionaryCache;
use anyhow::{Context, Result};
use hashbrown::HashMap;
use rusqlite::{types::ValueRef, Connection};
use std::collections::BTreeMap;

pub(super) fn load_paths(conn: &Connection) -> Result<HashMap<i64, String>> {
    Ok(conn
        .prepare_cached("SELECT path_id,path FROM path_dictionary")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

pub(super) fn root(conn: &Connection) -> Result<String> {
    let mut domains = Vec::new();
    let mut stmt = conn.prepare("SELECT domain,CASE WHEN typeof(digest)='blob' THEN lower(hex(digest)) ELSE digest END FROM domain_commitments WHERE owner_id=0 ORDER BY domain")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        domains.push(row?);
    }
    let mut metadata = Vec::new();
    let mut stmt = conn.prepare(
        "SELECT key,value FROM metadata WHERE key IN(?1,?2,?3,?4,?5,?6,?7,?8,?9)ORDER BY key",
    )?;
    let merkle_keys = [
        MetadataKey::SchemaVersion.as_str(),
        MetadataKey::IndexSemanticsVersion.as_str(),
        MetadataKey::IndexerEngine.as_str(),
        MetadataKey::WorkspaceRoot.as_str(),
        MetadataKey::Adapter.as_str(),
        MetadataKey::CorpusHash.as_str(),
        MetadataKey::CommitmentAlgorithm.as_str(),
        MetadataKey::InventorySnapshot.as_str(),
        MetadataKey::ManifestDigest.as_str(),
    ];
    for row in stmt.query_map(merkle_keys, |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        metadata.push(row?);
    }
    Ok(compute_merkle_root(&domains, &metadata))
}

fn parse_hex4(bytes: &[u8]) -> Result<u16> {
    let slice = bytes.get(..4).context("truncated unicode escape")?;
    anyhow::ensure!(
        slice.iter().all(u8::is_ascii_hexdigit),
        "invalid hex digit in commitment leaf key"
    );
    let hex = std::str::from_utf8(slice).context("invalid unicode escape")?;
    u16::from_str_radix(hex, 16).context("invalid hex digit in commitment leaf key")
}

fn unescape_unicode(bytes: &[u8], i: &mut usize) -> Result<char> {
    let first = parse_hex4(&bytes[*i + 1..])?;
    *i += 4;
    if (0xD800..=0xDBFF).contains(&first) {
        anyhow::ensure!(
            bytes.get(*i + 1..*i + 3) == Some(b"\\u"),
            "unpaired high surrogate"
        );
        let second = parse_hex4(&bytes[*i + 3..])?;
        anyhow::ensure!((0xDC00..=0xDFFF).contains(&second), "invalid low surrogate");
        *i += 6;
        let code = 0x10000 + (u32::from(first - 0xD800) << 10) + u32::from(second - 0xDC00);
        char::from_u32(code).context("invalid unicode scalar")
    } else {
        char::from_u32(u32::from(first)).context("unpaired surrogate")
    }
}

fn leaf_owner<'a>(key: &'a str, prefix: &str) -> Result<std::borrow::Cow<'a, str>> {
    let inner = key
        .strip_prefix(prefix)
        .and_then(|s| s.strip_suffix(']'))
        .and_then(|s| s.strip_prefix('"'))
        .and_then(|s| s.strip_suffix('"'))
        .context("invalid commitment leaf key")?;
    let bytes = inner.as_bytes();
    if !bytes.iter().any(|&b| b < 0x20 || b == b'"' || b == b'\\') {
        return Ok(std::borrow::Cow::Borrowed(inner));
    }
    let (mut out, mut i, mut chunk_start) = (String::with_capacity(inner.len()), 0, 0);
    while i < bytes.len() {
        match bytes[i] {
            0x00..=0x1f | b'"' => {
                anyhow::bail!("invalid unescaped character in commitment leaf key")
            }
            b'\\' => {
                out.push_str(&inner[chunk_start..i]);
                i += 1;
                anyhow::ensure!(i < bytes.len(), "truncated escape in commitment leaf key");
                let ch = match bytes[i] {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\x08',
                    b'f' => '\x0c',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    b'u' => unescape_unicode(bytes, &mut i)?,
                    _ => anyhow::bail!("invalid escape in commitment leaf key"),
                };
                out.push(ch);
                i += 1;
                chunk_start = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&inner[chunk_start..]);
    Ok(std::borrow::Cow::Owned(out))
}

pub(super) fn batch_insert_commitments(
    conn: &Connection,
    table: &str,
    entries: &BTreeMap<String, String>,
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut paths = PathDictionaryCache::new();
    paths.load_from_db(conn)?;
    batch_insert_commitments_with_paths(conn, table, entries, &mut paths)
}

pub(super) fn batch_insert_commitments_with_paths(
    conn: &Connection,
    table: &str,
    entries: &BTreeMap<String, String>,
    paths: &mut PathDictionaryCache,
) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let chunk_size =
        (usize::try_from(conn.limit(rusqlite::limits::Limit::SQLITE_LIMIT_VARIABLE_NUMBER))? / 3)
            .min(250);
    anyhow::ensure!(
        chunk_size > 0,
        "SQLite variable limit cannot fit a commitment row"
    );
    let prefix = format!("leaf:[\"{table}\",");
    let mut rows = Vec::with_capacity(entries.len());
    for (k, v) in entries {
        let owner = leaf_owner(k, &prefix)?;
        let owner_id = paths.get_or_insert(conn, owner.as_ref())?;
        let mut digest = [0u8; 32];
        hex::decode_to_slice(v, &mut digest)?;
        rows.push((owner_id, digest));
    }
    rows.sort_unstable_by_key(|(owner_id, _)| *owner_id);
    for chunk in rows.chunks(chunk_size) {
        insert_commitment_chunk(conn, table, chunk)?;
    }
    Ok(())
}

fn insert_commitment_chunk(
    conn: &Connection,
    table: &str,
    chunk: &[(i64, [u8; 32])],
) -> Result<()> {
    if chunk.is_empty() {
        return Ok(());
    }
    let mut sql = String::from("INSERT OR REPLACE INTO domain_commitments VALUES");
    for i in 0..chunk.len() {
        if i > 0 {
            sql.push(',');
        }
        sql.push_str("(?,?,?)");
    }
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut params_vec: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(chunk.len() * 3);
    for (k, v) in chunk {
        params_vec.push(&table);
        params_vec.push(k);
        params_vec.push(v);
    }
    stmt.execute(rusqlite::params_from_iter(params_vec))?;
    Ok(())
}

pub(super) fn decode_stored_digest(value: ValueRef<'_>) -> rusqlite::Result<String> {
    match value {
        ValueRef::Blob(bytes) => Ok(hex::encode(bytes)),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            }),
        other => Err(rusqlite::Error::InvalidColumnType(
            0,
            "digest".into(),
            other.data_type(),
        )),
    }
}

pub(super) fn stored(conn: &Connection, table: &str) -> Result<BTreeMap<String, String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.path,d.digest FROM domain_commitments d LEFT JOIN path_dictionary p ON p.path_id=d.owner_id WHERE d.domain=?1 AND d.owner_id!=0",
    )?;
    let rows = stmt
        .query_map([table], |r| {
            let owner: String = r.get(0)?;
            Ok((key(table, &owner), decode_stored_digest(r.get_ref(1)?)?))
        })?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaf_owner_decodes_plain_escaped_and_rejects_malformed_keys() {
        let prefix = "leaf:[\"files\",";
        let plain = key("files", "src/lib.rs");
        let decoded = leaf_owner(&plain, prefix).unwrap();
        assert!(matches!(decoded, std::borrow::Cow::Borrowed("src/lib.rs")));

        for owner in ["a\"b\\c/d", "line\n\r\t\x08\x0c", "caf\u{00e9}/😀.rs", ""] {
            let encoded = key("files", owner);
            assert_eq!(leaf_owner(&encoded, prefix).unwrap().as_ref(), owner);
        }
        assert_eq!(
            leaf_owner("leaf:[\"files\",\"a\\/b\\u00e9\\uD83D\\uDE00\"]", prefix)
                .unwrap()
                .as_ref(),
            "a/bé😀"
        );
        for bad in [
            "leaf:[\"nodes\",\"a\"]",
            "leaf:[\"files\",\"a\"",
            "leaf:[\"files\",a]",
            "leaf:[\"files\",\"a\"b\"]",
            "leaf:[\"files\",\"a\nb\"]",
            "leaf:[\"files\",\"a\\x\"]",
            "leaf:[\"files\",\"\\u12\"]",
            "leaf:[\"files\",\"\\u+041\"]",
            "leaf:[\"files\",\"\\uD83D\"]",
            "leaf:[\"files\",\"\\uDC00\"]",
            "leaf:[\"files\",\"\\uD83D\\u0041\"]",
        ] {
            assert!(leaf_owner(bad, prefix).is_err(), "must reject {bad}");
        }
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::store::schema::SCHEMA_DDL)
            .unwrap();
        let mut paths = PathDictionaryCache::new();
        paths.load_from_db(&conn).unwrap();
        let digest = "ab".repeat(32);
        let entries = BTreeMap::from([(key("files", "src/new.rs"), digest.clone())]);
        batch_insert_commitments_with_paths(&conn, "files", &entries, &mut paths).unwrap();
        let cached_id = paths.get_or_insert(&conn, "src/new.rs").unwrap();
        let entries2 = BTreeMap::from([(key("nodes", "src/new.rs"), digest)]);
        batch_insert_commitments_with_paths(&conn, "nodes", &entries2, &mut paths).unwrap();
        let db_id: i64 = conn
            .query_row(
                "SELECT owner_id FROM domain_commitments WHERE domain='nodes'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(db_id, cached_id);
    }
}
