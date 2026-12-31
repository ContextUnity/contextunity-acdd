use crate::{
    models::{stable_hash64, FileEntry, Node},
    store::commitments::{key as leaf_key, new_leaf_hasher, LeafEncode},
};
use anyhow::{Context, Result};
use hashbrown::HashMap;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) type OwnerHashers<'a> = HashMap<&'a str, Sha256>;
pub(super) type Leaves = BTreeMap<String, String>;

pub(super) struct NodeDomain<'a> {
    hashers: OwnerHashers<'a>,
}

impl<'a> NodeDomain<'a> {
    pub(super) fn new() -> Self {
        Self {
            hashers: OwnerHashers::new(),
        }
    }

    /// Hash one node row; `is_test` is the persisted value (syntax evidence or the file role).
    pub(super) fn push(
        &mut self,
        owner: &'a str,
        node: &Node,
        is_test: bool,
        details: &[u8],
    ) -> Result<()> {
        let line = i64::try_from(node.line).context("node line exceeds SQLite range")?;
        let end_line =
            i64::try_from(node.end_line).context("node end line exceeds SQLite range")?;
        let hasher = row_hasher(&mut self.hashers, "nodes", owner);
        hasher.encode_text(&node.id);
        hasher.encode_text(node.kind.as_str());
        hasher.encode_text(&node.name);
        hasher.encode_text(&node.qualname);
        hasher.encode_text(&node.path);
        hasher.encode_int(line);
        hasher.encode_int(end_line);
        hasher.encode_int(i64::from(is_test));
        hasher.encode_text(node.language.as_str());
        hasher.encode_int(i64::from(node.generated));
        hasher.encode_text(details);
        hasher.encode_int(stable_hash64(&node.id));
        Ok(())
    }

    pub(super) fn finish(self) -> BTreeMap<String, String> {
        finish_hashers("nodes", self.hashers)
    }
}

/// Computes the commitment leaf of one `local_facts` row from the values that row persists.
pub(crate) fn local_facts_leaf(
    file: &FileEntry,
    generated: bool,
    facts_blob: &[u8],
) -> (String, String) {
    let mut hasher = new_leaf_hasher("local_facts", &file.path);
    hasher.update([0xff]);
    hasher.encode_text(&file.path);
    hasher.encode_text(&file.digest);
    hasher.encode_text(&file.language);
    hasher.encode_int(i64::from(file.role.is_test()));
    hasher.encode_int(i64::from(generated));
    hasher.encode_blob(facts_blob);
    let key = leaf_key("local_facts", &file.path);
    let digest = hex::encode(hasher.finalize());
    (key, digest)
}

pub(super) fn row_hasher<'map, 'owner>(
    hashers: &'map mut OwnerHashers<'owner>,
    table: &str,
    owner: &'owner str,
) -> &'map mut Sha256 {
    let hasher = hashers
        .entry(owner)
        .or_insert_with(|| new_leaf_hasher(table, owner));
    hasher.update([0xff]);
    hasher
}

pub(super) fn finish_hashers(table: &'static str, hashers: OwnerHashers<'_>) -> Leaves {
    hashers
        .into_iter()
        .map(|(owner, hasher)| (leaf_key(table, owner), hex::encode(hasher.finalize())))
        .collect()
}
