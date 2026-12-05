use crate::models::tags::NodeKind;
use crate::models::{Facts, StatementFingerprint};
use crate::typed_facts::binary::{BinaryDecode, BinaryEncode};

/// Legacy v1 binary format header (`skeleton_hash` only).
const STATEMENT_SKELETONS_MAGIC_V1: &[u8] = b"ACDD-STMT-SKELETONS\0\x01";
/// Binary format header for v2 `statement_skeletons.skeleton_blob` compact statement tuples.
const STATEMENT_SKELETONS_MAGIC: &[u8] = b"ACDD-STMT-SKELETONS\0\x02";
const V2_TUPLE_BYTES: usize = 8 + 8 + 4 + 4 + 4;

/// Encodes compact `(hash, skeleton_hash, token_count, line, end_line)` tuples for all callables.
///
/// Emits a valid 25-byte v2 header+zero-count payload when `facts` has any callable
/// (`Function`/`Method`) with empty statement fingerprints so current-generation readers can
/// distinguish empty callables from missing/unmigrated rows without falling back to `local_facts`.
/// Returns `None` only when `facts` has neither callables nor statement fingerprints.
pub fn encode_statement_skeletons(facts: &Facts) -> Option<Vec<u8>> {
    let count = facts
        .statement_fingerprints
        .iter()
        .filter(|entry| !entry.statements.is_empty())
        .count();
    let has_callable = facts
        .nodes
        .iter()
        .any(|node| matches!(node.kind, NodeKind::Function | NodeKind::Method));
    if count == 0 && !has_callable {
        return None;
    }
    let count_u32 = u32::try_from(count).ok()?;
    let mut out = Vec::with_capacity(STATEMENT_SKELETONS_MAGIC.len() + 4 + count * 64);
    out.extend_from_slice(STATEMENT_SKELETONS_MAGIC);
    count_u32.encode(&mut out);
    for entry in &facts.statement_fingerprints {
        if entry.statements.is_empty() {
            continue;
        }
        entry.node_id.encode(&mut out);
        let stmt_count = u32::try_from(entry.statements.len()).ok()?;
        stmt_count.encode(&mut out);
        for stmt in &entry.statements {
            stmt.hash.encode(&mut out);
            stmt.skeleton_hash.encode(&mut out);
            u32::try_from(stmt.token_count).ok()?.encode(&mut out);
            u32::try_from(stmt.line).ok()?.encode(&mut out);
            u32::try_from(stmt.end_line).ok()?.encode(&mut out);
        }
    }
    Some(out)
}

fn decode_skeleton_entries<T>(
    blob: &[u8],
    magic: &[u8],
    entry_bytes: usize,
    mut decode_entry: impl FnMut(&[u8], &mut usize) -> Option<T>,
) -> Option<Vec<(String, Vec<T>)>> {
    let body = blob.strip_prefix(magic)?;
    let mut cursor = 0usize;
    let count = usize::try_from(u32::decode(body, &mut cursor)?).ok()?;
    let mut out = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let node_id = String::decode(body, &mut cursor)?;
        let stmt_count = usize::try_from(u32::decode(body, &mut cursor)?).ok()?;
        let remaining = body.len().checked_sub(cursor)?;
        if stmt_count > remaining / entry_bytes {
            return None;
        }
        let mut items = Vec::with_capacity(stmt_count);
        for _ in 0..stmt_count {
            items.push(decode_entry(body, &mut cursor)?);
        }
        out.push((node_id, items));
    }
    (cursor == body.len()).then_some(out)
}

/// Decodes a v2 `statement_skeletons.skeleton_blob` payload into full `StatementFingerprint` tuples.
pub fn decode_statement_skeleton_tuples(
    blob: &[u8],
) -> Option<Vec<(String, Vec<StatementFingerprint>)>> {
    decode_skeleton_entries(
        blob,
        STATEMENT_SKELETONS_MAGIC,
        V2_TUPLE_BYTES,
        |body, cursor| {
            let hash = u64::decode(body, cursor)?;
            let skeleton_hash = u64::decode(body, cursor)?;
            let token_count = u32::decode(body, cursor)? as usize;
            let line = u32::decode(body, cursor)? as usize;
            let end_line = u32::decode(body, cursor)? as usize;
            Some(StatementFingerprint {
                hash,
                skeleton_hash,
                line,
                end_line,
                token_count,
            })
        },
    )
}

/// Decodes a `statement_skeletons.skeleton_blob` payload into `(node_id, skeleton_hashes)` pairs.
///
/// Supports both v2 compact tuples and legacy v1 skeleton-only payloads.
pub fn decode_statement_skeletons(blob: &[u8]) -> Option<Vec<(String, Vec<u64>)>> {
    if blob.starts_with(STATEMENT_SKELETONS_MAGIC) {
        return decode_statement_skeleton_tuples(blob).map(|entries| {
            entries
                .into_iter()
                .map(|(node_id, stmts)| {
                    (
                        node_id,
                        stmts.into_iter().map(|s| s.skeleton_hash).collect(),
                    )
                })
                .collect()
        });
    }
    decode_skeleton_entries(
        blob,
        STATEMENT_SKELETONS_MAGIC_V1,
        std::mem::size_of::<u64>(),
        u64::decode,
    )
}

/// Hydrates `StatementFingerprint.skeleton_hash` fields in `facts` from a decoded skeleton blob.
pub(crate) fn hydrate_statement_skeletons(facts: &mut Facts, blob: &[u8]) -> bool {
    let Some(decoded) = decode_statement_skeletons(blob) else {
        return false;
    };
    let mut by_node: std::collections::HashMap<&str, &[u64]> =
        std::collections::HashMap::with_capacity(decoded.len());
    for (node_id, skeletons) in &decoded {
        by_node.insert(node_id.as_str(), skeletons.as_slice());
    }
    for entry in &mut facts.statement_fingerprints {
        if let Some(skeletons) = by_node.get(entry.node_id.as_str()) {
            if skeletons.len() == entry.statements.len() {
                for (stmt, &skeleton_hash) in entry.statements.iter_mut().zip(skeletons.iter()) {
                    stmt.skeleton_hash = skeleton_hash;
                }
            }
        }
    }
    true
}
