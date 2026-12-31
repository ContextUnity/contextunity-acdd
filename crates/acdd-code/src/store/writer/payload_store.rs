//! Bounded in-memory staging with positioned spool overflow.
use anyhow::{bail, Context, Result};
use std::{collections::BTreeMap, fs::File};

const RAW_PREPARED_STORAGE_MAGIC: &[u8] = b"ACDD-RAW-STORAGE\0\x02";

/// Contiguous packed string table backed by one string buffer and end offsets.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PackedStrings {
    pub(super) data: String,
    pub(super) ends: Vec<u32>,
}

impl PackedStrings {
    pub(super) fn append_with(&mut self, write: impl FnOnce(&mut String)) -> Result<()> {
        write(&mut self.data);
        let end = u32::try_from(self.data.len()).context("packed string buffer exceeds u32")?;
        self.ends.push(end);
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.ends.len()
    }

    pub(super) fn get(&self, index: usize) -> Option<&str> {
        let end = *self.ends.get(index)? as usize;
        let start = if index == 0 {
            0
        } else {
            *self.ends.get(index - 1)? as usize
        };
        self.data.get(start..end)
    }

    pub(super) fn is_valid(&self) -> bool {
        let mut prev = 0usize;
        for &end in &self.ends {
            let end = end as usize;
            if end < prev || end > self.data.len() || !self.data.is_char_boundary(end) {
                return false;
            }
            prev = end;
        }
        true
    }

    pub(super) fn memory_bytes(&self) -> usize {
        self.data.capacity().saturating_add(
            self.ends
                .capacity()
                .saturating_mul(std::mem::size_of::<u32>()),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NodeDocumentation {
    pub(super) index: u32,
    pub(super) doc: Option<serde_json::Value>,
    pub(super) docstring: Option<serde_json::Value>,
}

#[derive(Debug)]
pub(crate) struct PreparedCatalogStorage {
    pub(super) node_docs: Vec<NodeDocumentation>,
    pub(super) doc_bodies: Vec<(String, Vec<String>)>,
    pub(super) search_texts: PackedStrings,
    pub(super) reference_keys: Vec<String>,
    pub(super) leaves: BTreeMap<String, BTreeMap<String, String>>,
}

crate::struct_codecs! {
    PackedStrings { data, ends };
    NodeDocumentation { index, doc, docstring };
    PreparedCatalogStorage {
        node_docs,
        doc_bodies,
        search_texts,
        reference_keys,
        leaves
    };
}

impl PreparedCatalogStorage {
    pub(super) fn memory_bytes(&self) -> u64 {
        fn value_bytes(value: &serde_json::Value) -> usize {
            match value {
                serde_json::Value::String(s) => s.capacity(),
                serde_json::Value::Array(items) => items
                    .capacity()
                    .saturating_mul(std::mem::size_of::<serde_json::Value>())
                    .saturating_add(items.iter().map(value_bytes).sum::<usize>()),
                serde_json::Value::Object(items) => 1024usize.saturating_add(
                    items
                        .iter()
                        .map(|(k, v)| {
                            256usize
                                .saturating_add(k.capacity())
                                .saturating_add(value_bytes(v))
                        })
                        .sum::<usize>(),
                ),
                _ => 0,
            }
        }
        fn strings(items: &Vec<String>) -> usize {
            items
                .capacity()
                .saturating_mul(std::mem::size_of::<String>())
                .saturating_add(items.iter().map(String::capacity).sum::<usize>())
        }
        let node_docs = self
            .node_docs
            .capacity()
            .saturating_mul(std::mem::size_of::<NodeDocumentation>())
            .saturating_add(
                self.node_docs
                    .iter()
                    .map(|entry| {
                        entry.doc.as_ref().map_or(0, value_bytes)
                            + entry.docstring.as_ref().map_or(0, value_bytes)
                    })
                    .sum::<usize>(),
            );
        let doc_bodies = self
            .doc_bodies
            .capacity()
            .saturating_mul(std::mem::size_of::<(String, Vec<String>)>())
            .saturating_add(
                self.doc_bodies
                    .iter()
                    .map(|(content, invariants)| content.capacity() + strings(invariants))
                    .sum::<usize>(),
            );
        let leaves = 1024usize.saturating_add(
            self.leaves
                .iter()
                .map(|(domain, leaves)| {
                    1280usize
                        + domain.capacity()
                        + leaves
                            .iter()
                            .map(|(k, v)| 256usize + k.capacity() + v.capacity())
                            .sum::<usize>()
                })
                .sum::<usize>(),
        );
        let bytes = std::mem::size_of::<Self>()
            .saturating_add(node_docs)
            .saturating_add(doc_bodies)
            .saturating_add(self.search_texts.memory_bytes())
            .saturating_add(strings(&self.reference_keys))
            .saturating_add(leaves);
        u64::try_from(bytes).unwrap_or(u64::MAX)
    }

    pub(super) fn encode_spill(&self) -> Vec<u8> {
        use crate::semantic::typed_facts::binary::BinaryEncode;
        let mut raw = Vec::with_capacity(512);
        raw.extend_from_slice(RAW_PREPARED_STORAGE_MAGIC);
        self.encode(&mut raw);
        raw
    }
}

pub(super) fn decode_prepared_catalog_storage_payload(
    bytes: &[u8],
) -> Result<PreparedCatalogStorage> {
    use crate::semantic::typed_facts::binary::BinaryDecode;
    let raw = bytes
        .strip_prefix(RAW_PREPARED_STORAGE_MAGIC)
        .context("unsupported prepared catalog storage")?;
    let mut cursor = 0;
    let prepared = PreparedCatalogStorage::decode(raw, &mut cursor)
        .context("corrupted prepared catalog storage")?;
    anyhow::ensure!(
        cursor == raw.len()
            && prepared.search_texts.is_valid()
            && prepared
                .node_docs
                .windows(2)
                .all(|pair| pair[0].index < pair[1].index),
        "corrupted prepared catalog storage"
    );
    Ok(prepared)
}

/// A byte range in the stage-private spool.
#[derive(Debug, Clone, Copy)]
pub struct SpoolSlice {
    pub offset: u64,
    pub length: u64,
}

/// Prepared catalog rows held in memory or encoded in the spool.
#[derive(Debug)]
pub(crate) enum StagedPreparedStorage {
    InMemory(Box<PreparedCatalogStorage>),
    Spilled(SpoolSlice),
}

/// Tracks the bounded RAM allowance and next spool position.
pub(crate) struct PayloadStore {
    file: File,
    next_offset: u64,
    ram_bytes: u64,
    ram_budget: u64,
}

impl PayloadStore {
    pub fn new(file: File, ram_budget: u64) -> Self {
        Self {
            file,
            next_offset: 0,
            ram_bytes: 0,
            ram_budget,
        }
    }

    pub fn stage_prepared(
        &mut self,
        storage: PreparedCatalogStorage,
    ) -> Result<StagedPreparedStorage> {
        let size = storage.memory_bytes();
        if size <= self.ram_budget.saturating_sub(self.ram_bytes) {
            self.ram_bytes += size;
            Ok(StagedPreparedStorage::InMemory(Box::new(storage)))
        } else {
            Ok(StagedPreparedStorage::Spilled(
                self.spill(&storage.encode_spill())?,
            ))
        }
    }

    fn spill(&mut self, bytes: &[u8]) -> Result<SpoolSlice> {
        let length = u64::try_from(bytes.len()).context("staged payload length overflow")?;
        let offset = self.next_offset;
        self.next_offset = offset
            .checked_add(length)
            .context("staged payload spool offset overflow")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            let mut position = offset;
            let mut remaining = bytes;
            while !remaining.is_empty() {
                match self.file.write_at(remaining, position) {
                    Ok(0) => bail!("failed to write staged payload blob"),
                    Ok(n) => {
                        position += n as u64;
                        remaining = &remaining[n..];
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        #[cfg(not(unix))]
        {
            use std::io::{Seek, SeekFrom, Write};
            self.file.seek(SeekFrom::Start(offset))?;
            self.file.write_all(bytes)?;
        }
        Ok(SpoolSlice { offset, length })
    }

    pub fn flush(&mut self) -> Result<()> {
        std::io::Write::flush(&mut self.file)?;
        Ok(())
    }
}

pub(super) fn read_spool(file: &File, slice: SpoolSlice) -> Result<Vec<u8>> {
    let length = usize::try_from(slice.length).context("staged payload length overflow")?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .context("cannot reserve memory for staged payload")?;
    bytes.resize(length, 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        let mut offset = slice.offset;
        let mut remaining = bytes.as_mut_slice();
        while !remaining.is_empty() {
            match file.read_at(remaining, offset) {
                Ok(0) => {
                    bail!(
                        "unexpected EOF reading staged payload at offset {} (remaining {} bytes)",
                        offset,
                        remaining.len()
                    );
                }
                Ok(read_bytes) => {
                    remaining = &mut remaining[read_bytes..];
                    offset = offset
                        .checked_add(read_bytes as u64)
                        .context("staged payload offset overflow")?;
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err.into()),
            }
        }
    }
    #[cfg(not(unix))]
    {
        use std::io::{Read, Seek, SeekFrom};
        static SPOOL_READ_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = SPOOL_READ_LOCK
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut reader = file;
        reader.seek(SeekFrom::Start(slice.offset))?;
        reader.read_exact(&mut bytes)?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        models::{compact_graph::CompactGraph, FileEntry},
        semantic::typed_facts::{encode_facts, SymbolCatalog, TypedFacts},
        store::writer::{self, BuildInputs, StagedFilePayload},
    };
    use acdd_core::config::Adapter;
    use rusqlite::Connection;
    use std::{collections::BTreeMap, path::Path};

    #[test]
    fn corrupt_staged_spool_offset_fails_closed_in_populate_owned() {
        // The spool is only read: the staged offset points far past the end of this small file.
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let spool_file = root.join("Cargo.toml");
        let valid_blob = encode_facts(&TypedFacts::default()).unwrap();
        let mut stage_conn = Connection::open_in_memory().unwrap();
        let entry = FileEntry {
            path: "src/unit.rs".to_owned(),
            digest: "00".repeat(32),
            bytes: 10,
            mtime_ns: 1,
            identity: [0, 0, 0],
            language: "rust".to_owned(),
            is_doc: false,
            role: Default::default(),
        };
        let mut staged_payloads = BTreeMap::from([(
            entry.path.clone(),
            StagedFilePayload {
                storage_rows: Some(StagedPreparedStorage::Spilled(SpoolSlice {
                    offset: 999_999,
                    length: valid_blob.len() as u64,
                })),
                local_facts_leaf: Some((String::new(), String::new())),
            },
        )]);
        let err = writer::populate_owned(
            &mut stage_conn,
            writer::PopulateOwnedParams {
                root,
                adapter: &Adapter::default(),
                entries: std::slice::from_ref(&entry),
                skipped: &[],
                catalog: SymbolCatalog {
                    files: BTreeMap::from([(entry.path.clone(), TypedFacts::default())]),
                    occurrences: BTreeMap::new(),
                },
                build_inputs: BuildInputs {
                    manifest_digest: "test",
                    memory_budget: 8 * 1024 * 1024,
                    schema_ready: false,
                },
                staged_payloads: &mut staged_payloads,
                payload_spool_path: Some(&spool_file),
            },
            |_| CompactGraph::default(),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("EOF") || err.to_string().contains("staged"),
            "corrupt spool offset must fail closed: {err:#}"
        );
    }

    #[test]
    fn prepared_catalog_storage_round_trips() {
        use serde_json::json;

        let mut search_texts = PackedStrings::default();
        search_texts
            .append_with(|buf| buf.push_str("hello"))
            .unwrap();
        search_texts
            .append_with(|buf| buf.push_str("world"))
            .unwrap();
        let prepared = PreparedCatalogStorage {
            node_docs: vec![NodeDocumentation {
                index: 0,
                doc: Some(json!("hello doc")),
                docstring: Some(json!("hello docstring")),
            }],
            doc_bodies: vec![("section body".into(), vec!["INV-1".into()])],
            search_texts,
            reference_keys: vec!["callee".into()],
            leaves: Default::default(),
        };
        let encoded = prepared.encode_spill();
        assert!(decode_prepared_catalog_storage_payload(&encoded[..encoded.len() - 1]).is_err());
        let reopened = decode_prepared_catalog_storage_payload(&encoded).unwrap();
        assert_eq!(reopened.node_docs, prepared.node_docs);
        assert_eq!(reopened.doc_bodies, prepared.doc_bodies);
        assert_eq!(reopened.search_texts, prepared.search_texts);
        assert_eq!(reopened.search_texts.get(0), Some("hello"));
        assert_eq!(reopened.search_texts.get(1), Some("world"));
        assert_eq!(reopened.reference_keys, prepared.reference_keys);

        let invalid_packed = PreparedCatalogStorage {
            node_docs: vec![
                NodeDocumentation {
                    index: 1,
                    doc: Some(json!("a")),
                    docstring: None,
                },
                NodeDocumentation {
                    index: 1,
                    doc: Some(json!("b")),
                    docstring: None,
                },
            ],
            doc_bodies: Vec::new(),
            search_texts: PackedStrings {
                data: "ab".into(),
                ends: vec![2, 1],
            },
            reference_keys: Vec::new(),
            leaves: Default::default(),
        };
        assert!(decode_prepared_catalog_storage_payload(&invalid_packed.encode_spill()).is_err());
    }
}
