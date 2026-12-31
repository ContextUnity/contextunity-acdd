//! Pure Rust decoder for SQLite FTS5 segment postings.

use super::leaf_encoding::encode_row;
use crate::store::commitments::core::FtsDomain;
use anyhow::{bail, Context, Result};
use hashbrown::HashMap;
use rusqlite::{params, types::ValueRef, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

const FTS5_STRUCTURE_ROWID: i64 = 10;
const FTS5_STRUCTURE_V2: &[u8; 4] = b"\xff\x00\x00\x01";
const FTS5_MAX_SEGMENT: u32 = 2000;

fn fts5_segment_rowid(segid: i64, pgno: i64) -> Option<i64> {
    if !(1..=65535).contains(&segid) || !(0..(1i64 << 31)).contains(&pgno) {
        return None;
    }
    segid.checked_shl(37)?.checked_add(pgno)
}

/// Reads one FTS5 varint at `*at`, advances `at` past it, and narrows it to `T`.
fn next_varint<T: TryFrom<u64>>(bytes: &[u8], at: &mut usize) -> Option<T> {
    let bytes = bytes.get(*at..)?;
    let mut val = 0u64;
    for i in 0..8 {
        let b = *bytes.get(i)?;
        val = (val << 7) | u64::from(b & 0x7f);
        if b & 0x80 == 0 {
            *at += i + 1;
            return T::try_from(val).ok();
        }
    }
    val = (val << 8) | u64::from(*bytes.get(8)?);
    *at += 9;
    T::try_from(val).ok()
}

fn decode_fts5_segment_entry(s: &[u8], i: &mut usize, v2: bool) -> Option<Option<(i64, i64, i64)>> {
    let segid = next_varint::<u32>(s, i)?;
    let pgno_first = next_varint::<u32>(s, i)?;
    let pgno_last = next_varint::<u32>(s, i)?;
    if v2 {
        next_varint::<u64>(s, i)?;
        next_varint::<u64>(s, i)?;
        let n_pg_tomb = next_varint::<u32>(s, i)?;
        let n_entry_tomb = next_varint::<u64>(s, i)?;
        next_varint::<u64>(s, i)?;
        if n_pg_tomb > 0 || n_entry_tomb > 0 {
            return None;
        }
    }
    if segid == 0 || segid > 65535 || pgno_last < pgno_first || pgno_last >= (1 << 31) {
        return None;
    }
    Some((pgno_first > 0).then_some((
        i64::from(segid),
        i64::from(pgno_first),
        i64::from(pgno_last),
    )))
}

fn decode_fts5_structure_segments(s: &[u8]) -> Option<Vec<(i64, i64, i64)>> {
    if s.len() < 4 {
        return None;
    }
    let mut i = 4usize;
    let v2 = s.get(i..i + 4) == Some(FTS5_STRUCTURE_V2);
    if v2 {
        i += 4;
    }
    let n_level = next_varint::<u32>(s, &mut i)?;
    let mut n_segment = next_varint::<u32>(s, &mut i)?;
    if n_level > FTS5_MAX_SEGMENT || n_segment > FTS5_MAX_SEGMENT {
        return None;
    }
    next_varint::<u64>(s, &mut i)?;
    let mut segments = Vec::with_capacity(n_segment as usize);
    for _ in 0..n_level {
        let n_merge = next_varint::<u32>(s, &mut i)?;
        let n_total = next_varint::<u32>(s, &mut i)?;
        if n_total < n_merge || n_segment < n_total {
            return None;
        }
        n_segment -= n_total;
        let level_start = segments.len();
        for _ in 0..n_total {
            if let Some(segment) = decode_fts5_segment_entry(s, &mut i, v2)? {
                segments.push(segment);
            }
        }
        // Within each level (0 = newest level), later segments are newer (`fts5MultiIterNew`).
        segments[level_start..].reverse();
    }
    (n_segment == 0 && i == s.len()).then_some(segments)
}

struct Fts5SegCursor<'a> {
    pages: &'a [Vec<u8>],
    leaf: usize,
    off: usize,
    pgidx: usize,
    eod: usize,
    term: Vec<u8>,
    rowid: i64,
}

impl Fts5SegCursor<'_> {
    fn page_sz(p: &[u8]) -> Option<usize> {
        Some(usize::from(u16::from_be_bytes([*p.get(2)?, *p.get(3)?])))
    }

    fn next_page(&mut self) -> Option<bool> {
        self.leaf += 1;
        let p = self.pages.get(self.leaf)?;
        let sz = Self::page_sz(p)?;
        if !(4..=p.len()).contains(&sz) {
            return None;
        }
        self.pgidx = sz;
        self.eod = if sz >= p.len() {
            p.len() + 1
        } else {
            usize::try_from(next_varint::<u32>(p, &mut self.pgidx)?).ok()?
        };
        Some(true)
    }

    fn load_term(&mut self, n_keep: usize) -> Option<()> {
        let p = self.pages.get(self.leaf)?;
        let sz = Self::page_sz(p)?;
        if !(4..=p.len()).contains(&sz) || self.off >= sz {
            return None;
        }
        let n_new = usize::try_from(next_varint::<u32>(&p[..sz], &mut self.off)?).ok()?;
        let end = self.off.checked_add(n_new)?;
        if n_new == 0 || n_keep > self.term.len() || end > sz {
            return None;
        }
        self.term.truncate(n_keep);
        self.term.extend_from_slice(&p[self.off..end]);
        self.off = end;
        if self.pgidx >= p.len() {
            self.eod = p.len() + 1;
        } else {
            self.eod = self
                .eod
                .checked_add(usize::try_from(next_varint::<u32>(p, &mut self.pgidx)?).ok()?)?;
        }
        loop {
            let p = self.pages.get(self.leaf)?;
            let sz = Self::page_sz(p)?;
            if !(4..=p.len()).contains(&sz) {
                return None;
            }
            if self.off < sz {
                self.rowid = next_varint::<u64>(&p[..sz], &mut self.off)?.cast_signed();
                break;
            }
            self.next_page()?;
            self.off = 4;
        }
        Some(())
    }

    fn load_n_pos(&mut self) -> Option<(usize, bool)> {
        let p = self.pages.get(self.leaf)?;
        let sz = Self::page_sz(p)?;
        if self.off >= sz || sz > p.len() {
            return None;
        }
        let n = next_varint::<u32>(&p[..sz], &mut self.off)?;
        Some((usize::try_from(n >> 1).ok()?, n & 1 != 0))
    }
}

struct Fts5DecodeState<'a> {
    multi_segment: bool,
    seen_term_docs: hashbrown::HashSet<(u32, i64)>,
    term_map: HashMap<std::sync::Arc<[u8]>, u32>,
    terms: Vec<std::sync::Arc<[u8]>>,
    last_term_id: Option<u32>,
    documents: &'a mut FtsDocumentMap,
    column_sort_keys: &'a [u8],
    num_columns: usize,
    postings: Vec<FtsPosting>,
}

fn read_fts5_poslist(
    pages: &[Vec<u8>],
    cursor: &Fts5SegCursor<'_>,
    n_pos: usize,
    poslist: &mut Vec<u8>,
) -> Option<()> {
    poslist.clear();
    let (mut n_rem, mut cur_idx, mut chunk_start) = (n_pos, cursor.leaf, cursor.off);
    while n_rem > 0 {
        let p = pages.get(cur_idx)?;
        let sz = Fts5SegCursor::page_sz(p)?;
        if chunk_start > sz || sz > p.len() {
            return None;
        }
        let take = n_rem.min(sz - chunk_start);
        poslist.extend_from_slice(&p[chunk_start..chunk_start + take]);
        n_rem -= take;
        if n_rem > 0 {
            cur_idx += 1;
            chunk_start = 4;
        }
    }
    Some(())
}

fn intern_fts5_vocab_term(state: &mut Fts5DecodeState<'_>, vocab_term: &[u8]) -> Option<u32> {
    if state
        .last_term_id
        .is_none_or(|id| state.terms[id as usize].as_ref() != vocab_term)
    {
        state.last_term_id = Some(match state.term_map.get(vocab_term) {
            Some(&id) => id,
            None => {
                let id = u32::try_from(state.terms.len()).ok()?;
                let owned = std::sync::Arc::<[u8]>::from(vocab_term);
                state.term_map.insert(owned.clone(), id);
                state.terms.push(owned);
                id
            }
        });
    }
    state.last_term_id
}

fn decode_fts5_doc_postings(
    state: &mut Fts5DecodeState<'_>,
    term_id: u32,
    rowid: i64,
    poslist: &[u8],
) -> Option<()> {
    let document = state.documents.get_mut(&rowid)?;
    let identity_sort_key = document.identity_sort_key?;
    let mut pos_off = 0usize;
    let (mut cur_col, mut cur_off) = (0u32, 0u32);
    while pos_off < poslist.len() {
        let val = next_varint::<u32>(poslist, &mut pos_off)?;
        if val == 0 {
            return None;
        }
        if val == 1 {
            cur_col = next_varint::<u32>(poslist, &mut pos_off)?;
            cur_off = next_varint::<u32>(poslist, &mut pos_off)?.checked_sub(2)?;
        } else {
            cur_off = cur_off.checked_add(val - 2)?;
        }
        let col_idx = usize::try_from(cur_col).ok()?;
        if col_idx >= state.num_columns {
            return None;
        }
        document.token_counts[col_idx] = document.token_counts[col_idx].checked_add(1)?;
        state.postings.push(FtsPosting {
            term: term_id,
            identity_sort_key,
            column_index: u8::try_from(col_idx).ok()?,
            column_sort_key: state.column_sort_keys[col_idx],
            offset: i64::from(cur_off),
        });
    }
    Some(())
}

fn advance_term_or_delta(
    cursor: &mut Fts5SegCursor<'_>,
    page: &[u8],
    sz: usize,
    mut off: usize,
    check_first_be: bool,
) -> Option<bool> {
    if off >= cursor.eod {
        let ft_off = next_varint::<u32>(page, &mut { sz })?;
        let n_keep = if off == usize::try_from(ft_off).ok()? {
            0
        } else {
            usize::try_from(next_varint::<u32>(&page[..sz], &mut off)?).ok()?
        };
        cursor.off = off;
        cursor.load_term(n_keep)?;
    } else {
        let first = usize::from(u16::from_be_bytes([page[0], page[1]]));
        let start = off;
        let value = next_varint::<u64>(&page[..sz], &mut off)?;
        cursor.rowid = if check_first_be && start == first {
            value.cast_signed()
        } else {
            if value == 0 {
                return None;
            }
            let next = cursor.rowid.wrapping_add_unsigned(value);
            if next <= cursor.rowid {
                return None;
            }
            next
        };
        cursor.off = off;
    }
    Some(true)
}

fn advance_fts5_cursor(
    pages: &[Vec<u8>],
    cursor: &mut Fts5SegCursor<'_>,
    n_pos: usize,
) -> Option<bool> {
    let p = pages.get(cursor.leaf)?;
    let sz_leaf = Fts5SegCursor::page_sz(p)?;
    let i_off = cursor.off.checked_add(n_pos)?;
    if i_off < sz_leaf {
        return advance_term_or_delta(cursor, p, sz_leaf, i_off, false);
    }

    let mut rem = i_off - sz_leaf;
    loop {
        if cursor.leaf + 1 >= pages.len() {
            return (rem == 0).then_some(false);
        }
        cursor.next_page()?;
        let np = &pages[cursor.leaf];
        let sz = Fts5SegCursor::page_sz(np)?;
        if rem >= sz - 4 {
            rem -= sz - 4;
            continue;
        }
        return advance_term_or_delta(cursor, np, sz, 4 + rem, true);
    }
}

fn decode_fts5_segment_pages(pages: &[Vec<u8>], state: &mut Fts5DecodeState<'_>) -> Option<()> {
    let Some(leaf_idx) = pages.iter().position(|page| page.len() != 4) else {
        return Some(());
    };
    let first_page = &pages[leaf_idx];
    let sz_leaf0 = Fts5SegCursor::page_sz(first_page)?;
    if sz_leaf0 < 4 || sz_leaf0 >= first_page.len() {
        return None;
    }
    let mut pgidx = sz_leaf0;
    let first_term_off = next_varint::<u32>(first_page, &mut pgidx)?;
    if first_term_off != 4 {
        return None;
    }
    let mut cursor = Fts5SegCursor {
        pages,
        leaf: leaf_idx,
        off: 4,
        pgidx,
        eod: usize::try_from(first_term_off).ok()?,
        term: Vec::new(),
        rowid: 0,
    };
    cursor.load_term(0)?;
    let (mut n_pos, mut b_del) = cursor.load_n_pos()?;
    let mut poslist = Vec::new();

    loop {
        let Some(vocab_term) = cursor.term.strip_prefix(b"0") else {
            if cursor.term.first().is_some_and(|&b| b > b'0') {
                break;
            }
            return None;
        };

        read_fts5_poslist(pages, &cursor, n_pos, &mut poslist)?;
        let term_id = intern_fts5_vocab_term(state, vocab_term)?;
        let is_newest_for_term_doc =
            !state.multi_segment || state.seen_term_docs.insert((term_id, cursor.rowid));
        if is_newest_for_term_doc && !b_del {
            decode_fts5_doc_postings(state, term_id, cursor.rowid, &poslist)?;
        }
        if !advance_fts5_cursor(pages, &mut cursor, n_pos)? {
            break;
        }
        (n_pos, b_del) = cursor.load_n_pos()?;
    }
    Some(())
}

fn verify_fts5_fastpath_config(conn: &Connection, index: &str) -> Result<bool> {
    let mut config = conn.prepare(&format!(
        "SELECT k,v FROM {index}_config WHERE k IN ('version','detail')"
    ))?;
    let mut rows = config.query([])?;
    let mut version_ok = false;
    while let Some(row) = rows.next()? {
        match (row.get::<_, String>(0)?.as_str(), row.get_ref(1)?) {
            ("version", ValueRef::Integer(4) | ValueRef::Text(b"4")) => version_ok = true,
            ("detail", ValueRef::Text(b"full")) => (),
            _ => return Ok(false),
        }
    }
    Ok(version_ok)
}

fn load_fts5_segment_pages(
    page_stmt: &mut rusqlite::Statement<'_>,
    segid: i64,
    pgno_first: i64,
    pgno_last: i64,
) -> Result<Option<Vec<Vec<u8>>>> {
    let (Some(first_id), Some(last_id)) = (
        fts5_segment_rowid(segid, pgno_first),
        fts5_segment_rowid(segid, pgno_last),
    ) else {
        return Ok(None);
    };
    let Ok(expected_count) = usize::try_from(pgno_last - pgno_first + 1) else {
        return Ok(None);
    };
    let mut rows = page_stmt.query(params![first_id, last_id])?;
    let mut pages = Vec::with_capacity(expected_count.min(1024));
    let mut expected_id = first_id;
    while let Some(row) = rows.next()? {
        let row_id: i64 = row.get(0)?;
        let ValueRef::Blob(blob) = row.get_ref(1)? else {
            return Ok(None);
        };
        if row_id != expected_id {
            return Ok(None);
        }
        pages.push(blob.to_vec());
        expected_id += 1;
    }
    Ok((pages.len() == expected_count).then_some(pages))
}

/// Computes the canonical FTS digest directly from SQLite FTS5 `*_data` / `*_idx` shadow tables.
/// Returns `Ok(None)` when the index requires `fts_digest_vocab` fallback.
pub(crate) fn fts_digest_fastpath(conn: &Connection, table: &str) -> Result<Option<String>> {
    let table = match table {
        "node_search" => "node_search_postings",
        "doc_search" => "doc_search_postings",
        _ => table,
    };
    let Some(index) = table.strip_suffix("_postings") else {
        return Ok(None);
    };
    let vocab_table = match index {
        "node_search" => "node_search_commit_vocab",
        "doc_search" => "doc_search_commit_vocab",
        _ => return Ok(None),
    };
    let has_non_virtual_override: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE type='table' AND name=?1 AND sql NOT LIKE 'CREATE VIRTUAL TABLE%')",
        [vocab_table],
        |row| row.get(0),
    )?;
    if has_non_virtual_override {
        return Ok(None);
    }
    let Some(commitment_table) = FtsDomain::from_name(index) else {
        return Ok(None);
    };
    let spec = fts_commitment_spec(commitment_table);
    if !verify_fts5_fastpath_config(conn, index)? {
        return Ok(None);
    }
    let _: Option<i64> = conn
        .query_row(
            &format!("SELECT segid FROM {index}_idx LIMIT 1"),
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(structure_blob) = conn
        .query_row(
            &format!("SELECT block FROM {index}_data WHERE id=?1"),
            [FTS5_STRUCTURE_ROWID],
            |row| match row.get_ref(0)? {
                ValueRef::Blob(b) => Ok(Some(b.to_vec())),
                _ => Ok(None),
            },
        )
        .optional()?
        .flatten()
    else {
        return Ok(None);
    };
    let Some(segments) = decode_fts5_structure_segments(&structure_blob) else {
        return Ok(None);
    };
    let (mut documents, owner_ids) = load_fts_documents(conn, &spec)?;
    if documents
        .values()
        .any(|doc| doc.identity_sort_key.is_none())
    {
        return Ok(None);
    }
    let column_sort_keys = fts_column_sort_keys(spec.columns)?;

    let mut state = Fts5DecodeState {
        multi_segment: segments.len() > 1,
        seen_term_docs: hashbrown::HashSet::new(),
        term_map: HashMap::new(),
        terms: Vec::new(),
        last_term_id: None,
        documents: &mut documents,
        column_sort_keys: &column_sort_keys,
        num_columns: spec.columns.len(),
        postings: Vec::new(),
    };

    let mut page_stmt = conn.prepare(&format!(
        "SELECT id, block FROM {index}_data WHERE id >= ?1 AND id <= ?2 ORDER BY id ASC"
    ))?;
    for (segid, pgno_first, pgno_last) in segments {
        let Some(pages) = load_fts5_segment_pages(&mut page_stmt, segid, pgno_first, pgno_last)?
        else {
            return Ok(None);
        };
        if decode_fts5_segment_pages(&pages, &mut state).is_none() {
            return Ok(None);
        }
    }
    drop(page_stmt);

    let Fts5DecodeState {
        terms, postings, ..
    } = state;
    let mut h = Sha256::new();
    h.update(table);
    if let Err(err) =
        finalize_fts_postings_digest(&mut h, &spec, &documents, &owner_ids, terms, postings)
    {
        if !conn.is_autocommit() {
            return Ok(None);
        }
        return Err(err);
    }
    Ok(Some(hex::encode(h.finalize())))
}

pub(super) fn fts_digest(conn: &Connection, table: &str, order_by: &str) -> Result<String> {
    if !matches!(table, "node_search_postings" | "doc_search_postings") {
        return fts_digest_vocab(conn, table, order_by);
    }
    let snapshot = if conn.is_autocommit() {
        Some(conn.unchecked_transaction()?)
    } else {
        None
    };
    let digest = match fts_digest_fastpath(conn, table)? {
        Some(digest) => digest,
        None => fts_digest_vocab(conn, table, order_by)?,
    };
    if let Some(snapshot) = snapshot {
        snapshot.commit()?;
    }
    Ok(digest)
}

pub(super) const FTS: &[(&str, &str)] = &[
    ("node_search_postings", "term,doc,col,offset"),
    ("node_search_config", "k"),
    ("doc_search_postings", "term,doc,col,offset"),
    ("doc_search_config", "k"),
];

fn append_text(buffer: &mut Vec<u8>, text: &[u8]) {
    buffer.push(b't');
    buffer.extend_from_slice(&(text.len() as u64).to_le_bytes());
    buffer.extend_from_slice(text);
}

fn append_integer(buffer: &mut Vec<u8>, value: i64) {
    buffer.push(b'i');
    buffer.extend_from_slice(&value.to_le_bytes());
}

fn append_fts_posting(
    buffer: &mut Vec<u8>,
    term: &[u8],
    identity: FtsRowIdentityRef<'_>,
    column: &[u8],
    offset: i64,
) {
    buffer.push(0xff);
    append_text(buffer, term);
    match identity {
        FtsRowIdentityRef::NodeHash(node_hash) => append_integer(buffer, node_hash),
        FtsRowIdentityRef::DocId(doc_id) => append_text(buffer, doc_id),
    }
    append_text(buffer, column);
    append_integer(buffer, offset);
}

fn ensure_fts_vocab(conn: &Connection, index: &str) -> Result<&'static str> {
    let (table, create_sql) = match index {
        "node_search" => (
            "node_search_commit_vocab",
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.node_search_commit_vocab \
             USING fts5vocab(main,node_search,'instance')",
        ),
        "doc_search" => (
            "doc_search_commit_vocab",
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.doc_search_commit_vocab \
             USING fts5vocab(main,doc_search,'instance')",
        ),
        _ => anyhow::bail!("unsupported FTS commitment index: {index}"),
    };
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get(0),
    )?;
    if exists {
        return Ok(table);
    }

    let query_only: i64 = conn.query_row("PRAGMA query_only", [], |row| row.get(0))?;
    if query_only != 0 {
        conn.pragma_update(None, "query_only", false)?;
    }
    let create_result = conn.execute_batch(create_sql);
    let restore_result = if query_only != 0 {
        conn.pragma_update(None, "query_only", true)
    } else {
        Ok(())
    };
    create_result?;
    restore_result?;
    Ok(table)
}

pub(super) fn decode_fts5_size_array(bytes: &[u8], columns: usize) -> Result<[u32; 3]> {
    let mut offset = 0;
    let mut sizes = [0; 3];
    for size in sizes.iter_mut().take(columns) {
        let mut value = 0u32;
        let mut encoded_bytes = 0;
        loop {
            let byte = *bytes
                .get(offset)
                .context("truncated FTS5 document-size vector")?;
            offset += 1;
            encoded_bytes += 1;
            anyhow::ensure!(encoded_bytes <= 5, "oversized FTS5 document-size value");
            value = value
                .checked_mul(128)
                .and_then(|value| value.checked_add(u32::from(byte & 0x7f)))
                .context("FTS5 document-size value overflow")?;
            if byte & 0x80 == 0 {
                break;
            }
        }
        *size = value;
    }
    anyhow::ensure!(
        offset == bytes.len(),
        "FTS5 document-size vector has trailing bytes"
    );
    Ok(sizes)
}

pub(super) struct FtsCommitmentSpec {
    pub(super) docsize_table: &'static str,
    pub(super) fts_table: &'static str,
    pub(super) owner_join: &'static str,
    pub(super) identity: &'static str,
    pub(super) identity_kind: FtsIdentityKind,
    pub(super) columns: &'static [&'static str],
}

#[derive(Clone, Copy)]
pub(super) enum FtsIdentityKind {
    NodeHash,
    DocId,
}

enum FtsRowIdentity {
    NodeHash(i64),
    DocId(Vec<u8>),
}

enum FtsRowIdentityRef<'a> {
    NodeHash(i64),
    DocId(&'a [u8]),
}

pub(super) struct FtsDocument {
    pub(super) identity_sort_key: Option<i64>,
    pub(super) sizes: [u32; 3],
    pub(super) token_counts: [u32; 3],
}

pub(super) type FtsDocumentMap = HashMap<i64, FtsDocument>;
pub(super) type FtsOwnerIds = Vec<Vec<u8>>;

pub(super) struct FtsPosting {
    pub(super) term: u32,
    pub(super) identity_sort_key: i64,
    pub(super) column_index: u8,
    pub(super) column_sort_key: u8,
    pub(super) offset: i64,
}

pub(super) fn fts_commitment_spec(index: FtsDomain) -> FtsCommitmentSpec {
    match index {
        FtsDomain::NodeSearch => FtsCommitmentSpec {
            docsize_table: "node_search_docsize",
            fts_table: "node_search",
            owner_join: "LEFT JOIN nodes AS n ON n.node_hash=d.id",
            identity: "n.node_hash",
            identity_kind: FtsIdentityKind::NodeHash,
            columns: &["search_text"],
        },
        FtsDomain::DocSearch => FtsCommitmentSpec {
            docsize_table: "doc_search_docsize",
            fts_table: "doc_search",
            owner_join: "LEFT JOIN doc_sections AS s ON s.rowid=d.id",
            identity: "s.doc_id",
            identity_kind: FtsIdentityKind::DocId,
            columns: &["section_title", "content", "invariants"],
        },
    }
}

pub(super) fn load_fts_documents(
    conn: &Connection,
    spec: &FtsCommitmentSpec,
) -> Result<(FtsDocumentMap, FtsOwnerIds)> {
    let mut stmt = conn.prepare(&format!(
        "SELECT d.id,{identity},d.sz
         FROM {docsize} AS d
         {owner_join}",
        identity = spec.identity,
        owner_join = spec.owner_join,
        docsize = spec.docsize_table,
    ))?;
    let mut rows = stmt.query([])?;
    let mut documents = Vec::new();
    while let Some(row) = rows.next()? {
        let doc: i64 = row.get(0)?;
        let identity = match (spec.identity_kind, row.get_ref(1)?) {
            (FtsIdentityKind::NodeHash, ValueRef::Integer(node_hash)) => {
                Some(FtsRowIdentity::NodeHash(node_hash))
            }
            (FtsIdentityKind::DocId, ValueRef::Text(doc_id)) => {
                Some(FtsRowIdentity::DocId(doc_id.to_vec()))
            }
            (_, ValueRef::Null) => None,
            _ => anyhow::bail!("invalid FTS5 owner identity: {}:{doc}", spec.fts_table),
        };
        let ValueRef::Blob(size_blob) = row.get_ref(2)? else {
            bail!(
                "missing active FTS5 docsize row: {}:{doc}",
                spec.docsize_table
            );
        };
        let sizes = decode_fts5_size_array(size_blob, spec.columns.len()).with_context(|| {
            format!("invalid FTS5 document sizes: {}:{doc}", spec.docsize_table)
        })?;
        documents.push((doc, identity, sizes));
    }

    let mut owner_ids: Vec<Vec<u8>> = documents
        .iter()
        .filter_map(|(_, identity, _)| match identity {
            Some(FtsRowIdentity::DocId(doc_id)) => Some(doc_id.clone()),
            _ => None,
        })
        .collect();
    owner_ids.sort_unstable();
    owner_ids.dedup();
    let owner_ranks: HashMap<Vec<u8>, i64> = owner_ids
        .iter()
        .enumerate()
        .map(|(rank, doc_id)| Ok((doc_id.clone(), i64::try_from(rank)?)))
        .collect::<Result<_>>()?;

    let mut by_doc = HashMap::with_capacity(documents.len());
    for (doc, identity, sizes) in documents {
        let identity_sort_key = match identity.as_ref() {
            Some(FtsRowIdentity::NodeHash(node_hash)) => Some(*node_hash),
            Some(FtsRowIdentity::DocId(doc_id)) => owner_ranks.get(doc_id).copied(),
            None => None,
        };
        by_doc.insert(
            doc,
            FtsDocument {
                identity_sort_key,
                sizes,
                token_counts: [0; 3],
            },
        );
    }
    Ok((by_doc, owner_ids))
}

fn validate_fts_docsize(
    spec: &FtsCommitmentSpec,
    documents: &HashMap<i64, FtsDocument>,
) -> Result<()> {
    for (doc, document) in documents {
        for (column_index, column) in spec.columns.iter().enumerate() {
            anyhow::ensure!(
                document.sizes[column_index] == document.token_counts[column_index],
                "FTS5 document size mismatch: {}:{doc} column {column}",
                spec.docsize_table
            );
        }
    }
    Ok(())
}

pub(super) fn finalize_fts_postings_digest<T: AsRef<[u8]> + Ord>(
    h: &mut Sha256,
    spec: &FtsCommitmentSpec,
    documents: &FtsDocumentMap,
    owner_ids: &FtsOwnerIds,
    terms: Vec<T>,
    mut postings: Vec<FtsPosting>,
) -> Result<()> {
    let terms = if terms.windows(2).all(|w| w[0] < w[1]) {
        terms
    } else {
        let mut sorted_indexed: Vec<(u32, T)> = terms
            .into_iter()
            .enumerate()
            .map(|(i, t)| Ok((u32::try_from(i)?, t)))
            .collect::<Result<_>>()?;
        sorted_indexed.sort_unstable_by(|a, b| a.1.cmp(&b.1));
        let mut remap = vec![0u32; sorted_indexed.len()];
        let mut sorted_terms = Vec::with_capacity(sorted_indexed.len());
        for (new_rank, (old_id, term)) in sorted_indexed.into_iter().enumerate() {
            remap[old_id as usize] = u32::try_from(new_rank)?;
            sorted_terms.push(term);
        }
        for posting in &mut postings {
            posting.term = remap[posting.term as usize];
        }
        sorted_terms
    };

    postings.sort_unstable_by_key(|posting| {
        (
            posting.term,
            posting.identity_sort_key,
            posting.column_sort_key,
            posting.offset,
        )
    });
    let mut encoded_rows = Vec::with_capacity(256 * 1024);
    for posting in postings {
        let identity = match spec.identity_kind {
            FtsIdentityKind::NodeHash => FtsRowIdentityRef::NodeHash(posting.identity_sort_key),
            FtsIdentityKind::DocId => {
                let rank = usize::try_from(posting.identity_sort_key)?;
                FtsRowIdentityRef::DocId(
                    owner_ids
                        .get(rank)
                        .context("sorted FTS5 posting lost its document identity")?,
                )
            }
        };
        append_fts_posting(
            &mut encoded_rows,
            terms
                .get(posting.term as usize)
                .context("sorted FTS5 posting lost its term")?
                .as_ref(),
            identity,
            spec.columns[posting.column_index as usize].as_bytes(),
            posting.offset,
        );
        if encoded_rows.len() >= 256 * 1024 {
            h.update(&encoded_rows);
            encoded_rows.clear();
        }
    }
    h.update(&encoded_rows);
    validate_fts_docsize(spec, documents)?;
    Ok(())
}

pub(super) fn fts_column_sort_keys(columns: &[&str]) -> Result<Vec<u8>> {
    let mut column_order: Vec<usize> = (0..columns.len()).collect();
    column_order.sort_unstable_by_key(|column| columns[*column].as_bytes());
    let mut column_sort_keys = vec![0; columns.len()];
    for (rank, column) in column_order.into_iter().enumerate() {
        column_sort_keys[column] = u8::try_from(rank)?;
    }
    Ok(column_sort_keys)
}

/// Computes the canonical FTS digest using SQLite's instance vocabulary.
pub(crate) fn fts_digest_vocab(conn: &Connection, table: &str, order_by: &str) -> Result<String> {
    let table = match table {
        "node_search" => "node_search_postings",
        "doc_search" => "doc_search_postings",
        _ => table,
    };
    let mut h = Sha256::new();
    h.update(table);
    if let Some(index) = table.strip_suffix("_postings") {
        let vocab = ensure_fts_vocab(conn, index)?;
        let spec = fts_commitment_spec(
            FtsDomain::from_name(index)
                .with_context(|| format!("unsupported FTS commitment index: {index}"))?,
        );
        let (mut documents, owner_ids) = load_fts_documents(conn, &spec)?;
        let column_sort_keys = fts_column_sort_keys(spec.columns)?;
        let mut stmt = conn.prepare(&format!(
            "SELECT v.term,v.col,v.offset,v.doc FROM temp.{vocab} AS v"
        ))?;
        let mut rows = stmt.query([])?;
        let mut term_map: HashMap<Vec<u8>, u32> = HashMap::new();
        let mut terms: Vec<Vec<u8>> = Vec::new();
        let mut last_term: Vec<u8> = Vec::new();
        let mut last_term_id: u32 = 0;
        let mut postings = Vec::new();
        while let Some(row) = rows.next()? {
            let term_bytes = match row.get_ref(0)? {
                ValueRef::Text(term) => term,
                _ => anyhow::bail!("invalid FTS5 vocabulary term in {table}"),
            };
            let term_id = if !terms.is_empty() && term_bytes == last_term.as_slice() {
                last_term_id
            } else if let Some(&id) = term_map.get(term_bytes) {
                last_term.clear();
                last_term.extend_from_slice(term_bytes);
                last_term_id = id;
                id
            } else {
                let id = u32::try_from(terms.len())?;
                let owned = term_bytes.to_vec();
                term_map.insert(owned.clone(), id);
                last_term.clear();
                last_term.extend_from_slice(term_bytes);
                last_term_id = id;
                terms.push(owned);
                id
            };
            let column = match row.get_ref(1)? {
                ValueRef::Text(column) => column,
                _ => anyhow::bail!("invalid FTS5 document-size column in {table}"),
            };
            let column_index = spec
                .columns
                .iter()
                .position(|candidate| candidate.as_bytes() == column)
                .with_context(|| {
                    format!(
                        "unknown FTS5 document-size column: {index}:{}",
                        String::from_utf8_lossy(column)
                    )
                })?;
            let doc: i64 = row.get(3)?;
            let document = documents
                .get_mut(&doc)
                .with_context(|| format!("FTS5 postings refer to missing owner rows: {table}"))?;
            let identity_sort_key = document
                .identity_sort_key
                .with_context(|| format!("FTS5 postings refer to missing owner rows: {table}"))?;
            document.token_counts[column_index] = document.token_counts[column_index]
                .checked_add(1)
                .context("FTS5 token count exceeds document-size range")?;
            postings.push(FtsPosting {
                term: term_id,
                identity_sort_key,
                column_index: u8::try_from(column_index)?,
                column_sort_key: column_sort_keys[column_index],
                offset: row.get(2)?,
            });
        }
        drop(rows);
        drop(stmt);

        finalize_fts_postings_digest(&mut h, &spec, &documents, &owner_ids, terms, postings)?;
    } else {
        let mut stmt = conn.prepare(&format!("SELECT * FROM {table} ORDER BY {order_by}"))?;
        let columns = stmt.column_count();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            encode_row(&mut h, row, columns)?;
        }
    }
    Ok(hex::encode(h.finalize()))
}
