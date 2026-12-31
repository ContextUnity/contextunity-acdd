//! String-table codec: the durable `TypedFacts` wire form, interning repeated paths, kinds,
//! languages, and symbol identifiers into one table ahead of the body.

use super::binary::{collection_count, encode_items, encode_len, BinaryDecode, BinaryEncode};
use super::bundle::TypedFacts;
use super::flow_store::{FlowState, FlowStore};
use super::semantic_store::{SemanticEntry, SemanticState};
use crate::models::facts::Facts;
use crate::models::types::{CallableFingerprints, Diagnostic, DocSection, Edge, Node, Reference};

const STRING_TABLE_MAGIC: &[u8] = b"ACDD-STRTAB\x01";

struct StringTableEncoder<'a> {
    index: hashbrown::HashMap<&'a str, u32>,
    strings: Vec<&'a str>,
}

impl<'a> StringTableEncoder<'a> {
    fn new() -> Self {
        Self {
            index: hashbrown::HashMap::new(),
            strings: Vec::new(),
        }
    }

    fn intern(&mut self, value: &'a str, out: &mut Vec<u8>) {
        use std::hash::BuildHasher;
        let hash = self.index.hasher().hash_one(value);
        let next_id = u32::try_from(self.strings.len()).expect("string table fits u32");
        let id = match self
            .index
            .raw_entry_mut()
            .from_hash(hash, |&existing| existing == value)
        {
            hashbrown::hash_map::RawEntryMut::Occupied(occupied) => *occupied.get(),
            hashbrown::hash_map::RawEntryMut::Vacant(vacant) => {
                vacant.insert_hashed_nocheck(hash, value, next_id);
                self.strings.push(value);
                next_id
            }
        };
        id.encode(out);
    }

    fn intern_opt(&mut self, value: &'a Option<String>, out: &mut Vec<u8>) {
        value.is_some().encode(out);
        if let Some(value) = value {
            self.intern(value, out);
        }
    }
}

fn decode_str_from_table<'a>(
    table: &[&'a str],
    bytes: &[u8],
    cursor: &mut usize,
) -> Option<&'a str> {
    let idx = usize::try_from(u32::decode(bytes, cursor)?).ok()?;
    table.get(idx).copied()
}

fn decode_opt_string_from_table(
    table: &[&str],
    bytes: &[u8],
    cursor: &mut usize,
) -> Option<Option<String>> {
    if bool::decode(bytes, cursor)? {
        Some(Some(
            decode_str_from_table(table, bytes, cursor)?.to_owned(),
        ))
    } else {
        Some(None)
    }
}

impl TypedFacts {
    /// Encodes `TypedFacts` using a deduplicated binary string table for repeated paths, kinds,
    /// languages, and symbol identifiers.
    pub fn encode_with_string_table(&self, buf: &mut Vec<u8>) {
        let mut table = StringTableEncoder::new();
        let mut body = Vec::with_capacity(self.facts.nodes.len() * 64 + 128);

        encode_len(self.facts.nodes.len(), &mut body);
        for node in &self.facts.nodes {
            table.intern(&node.id, &mut body);
            table.intern(node.kind.as_str(), &mut body);
            table.intern(&node.name, &mut body);
            table.intern(&node.qualname, &mut body);
            table.intern(&node.path, &mut body);
            node.line.encode(&mut body);
            node.end_line.encode(&mut body);
            node.is_test.encode(&mut body);
            table.intern(node.language.as_str(), &mut body);
            node.generated.encode(&mut body);
            node.details.encode(&mut body);
            node.native_semantic.encode(&mut body);
        }

        encode_len(self.facts.edges.len(), &mut body);
        for edge in &self.facts.edges {
            table.intern(&edge.src, &mut body);
            table.intern(&edge.dst, &mut body);
            table.intern(&edge.kind, &mut body);
            table.intern(&edge.path, &mut body);
            edge.line.encode(&mut body);
            table.intern(&edge.evidence, &mut body);
            table.intern(&edge.confidence, &mut body);
            edge.in_loop.encode(&mut body);
        }

        encode_len(self.facts.references.len(), &mut body);
        for reference in &self.facts.references {
            table.intern(&reference.source, &mut body);
            table.intern(&reference.expression, &mut body);
            table.intern(&reference.kind, &mut body);
            reference.line.encode(&mut body);
            reference.column.encode(&mut body);
            table.intern_opt(&reference.alias, &mut body);
            table.intern_opt(&reference.module, &mut body);
            reference.dynamic.encode(&mut body);
            reference.receiver_hint.encode(&mut body);
            reference.in_loop.encode(&mut body);
        }

        encode_len(self.facts.docs.len(), &mut body);
        for doc in &self.facts.docs {
            table.intern(doc.doc_id.as_str(), &mut body);
            table.intern(&doc.path, &mut body);
            table.intern(&doc.section_title, &mut body);
            table.intern(&doc.doc_type, &mut body);
            doc.content.encode(&mut body);
            doc.invariants.encode(&mut body);
            doc.referenced_symbols.encode(&mut body);
            doc.mtime.encode(&mut body);
            doc.size.encode(&mut body);
            doc.is_invariant.encode(&mut body);
        }

        encode_len(self.facts.errors.len(), &mut body);
        for error in &self.facts.errors {
            table.intern(&error.path, &mut body);
            error.line.encode(&mut body);
            error.end_line.max(error.line).encode(&mut body);
            error.message.encode(&mut body);
        }

        encode_items(self.facts.pending_flow_nodes.iter(), &mut body);
        encode_len(
            self.facts.activation_signals.syntax_attributes.len(),
            &mut body,
        );
        for attribute in &self.facts.activation_signals.syntax_attributes {
            table.intern(attribute, &mut body);
        }

        encode_len(self.facts.statement_fingerprints.len(), &mut body);
        for entry in &self.facts.statement_fingerprints {
            table.intern(entry.node_id.as_str(), &mut body);
            entry.statements.encode(&mut body);
        }

        let flow_entries = self.flows.cache_entries();
        encode_len(flow_entries.len(), &mut body);
        for (owner, state) in flow_entries {
            table.intern(owner, &mut body);
            state.encode(&mut body);
        }

        let uncertainty_entries = self.flows.named_uncertainty_entries();
        encode_len(uncertainty_entries.len(), &mut body);
        for (owner, markers) in uncertainty_entries {
            table.intern(owner, &mut body);
            markers.encode(&mut body);
        }

        let fault_entries = self.flows.named_uncertainty_faults();
        encode_len(fault_entries.len(), &mut body);
        for owner in fault_entries {
            table.intern(owner, &mut body);
        }

        let semantic_entries = self.facts.semantic.entries();
        encode_len(semantic_entries.len(), &mut body);
        for (index, entry) in semantic_entries {
            index.encode(&mut body);
            table.intern(&entry.owner, &mut body);
            entry.line.encode(&mut body);
            table.intern(&entry.qualname, &mut body);
            entry.state.encode(&mut body);
        }

        buf.extend_from_slice(STRING_TABLE_MAGIC);
        encode_len(table.strings.len(), buf);
        for s in &table.strings {
            s.encode(buf);
        }
        buf.extend_from_slice(&body);
    }

    /// Decodes `TypedFacts` from either string-table format or legacy un-tabled binary format.
    pub fn decode_with_string_table(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        let rest = bytes.get(*cursor..)?;
        if !rest.starts_with(STRING_TABLE_MAGIC) {
            return Self::decode(bytes, cursor);
        }
        *cursor += STRING_TABLE_MAGIC.len();
        let table_len = collection_count(bytes, cursor)?;
        let mut table = Vec::with_capacity(table_len);
        for _ in 0..table_len {
            let len = usize::try_from(u32::decode(bytes, cursor)?).ok()?;
            let end = cursor.checked_add(len)?;
            let value = std::str::from_utf8(bytes.get(*cursor..end)?).ok()?;
            *cursor = end;
            table.push(value);
        }

        let node_count = collection_count(bytes, cursor)?;
        let mut nodes = Vec::with_capacity(node_count);
        for _ in 0..node_count {
            nodes.push(Node {
                id: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                kind: crate::models::tags::NodeKind::parse(decode_str_from_table(
                    &table, bytes, cursor,
                )?)?,
                name: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                qualname: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                path: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                line: usize::decode(bytes, cursor)?,
                end_line: usize::decode(bytes, cursor)?,
                is_test: bool::decode(bytes, cursor)?,
                language: crate::models::tags::LanguageId::parse(decode_str_from_table(
                    &table, bytes, cursor,
                )?)?,
                generated: bool::decode(bytes, cursor)?,
                details: serde_json::Value::decode(bytes, cursor)?,
                native_semantic: Option::decode(bytes, cursor)?,
            });
        }

        let edge_count = collection_count(bytes, cursor)?;
        let mut edges = Vec::with_capacity(edge_count);
        for _ in 0..edge_count {
            edges.push(Edge {
                src: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                dst: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                kind: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                path: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                line: usize::decode(bytes, cursor)?,
                evidence: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                confidence: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                in_loop: bool::decode(bytes, cursor)?,
            });
        }

        let ref_count = collection_count(bytes, cursor)?;
        let mut references = Vec::with_capacity(ref_count);
        for _ in 0..ref_count {
            references.push(Reference {
                source: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                expression: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                kind: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                line: usize::decode(bytes, cursor)?,
                column: usize::decode(bytes, cursor)?,
                alias: decode_opt_string_from_table(&table, bytes, cursor)?,
                module: decode_opt_string_from_table(&table, bytes, cursor)?,
                dynamic: bool::decode(bytes, cursor)?,
                receiver_hint: Option::decode(bytes, cursor)?,
                in_loop: bool::decode(bytes, cursor)?,
            });
        }

        let doc_count = collection_count(bytes, cursor)?;
        let mut docs = Vec::with_capacity(doc_count);
        for _ in 0..doc_count {
            docs.push(DocSection {
                doc_id: acdd_core::contracts::ids::DocId::new(decode_str_from_table(
                    &table, bytes, cursor,
                )?)
                .ok()?,
                path: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                section_title: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                doc_type: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                content: String::decode(bytes, cursor)?,
                invariants: Vec::decode(bytes, cursor)?,
                referenced_symbols: Vec::decode(bytes, cursor)?,
                mtime: f64::decode(bytes, cursor)?,
                size: u64::decode(bytes, cursor)?,
                is_invariant: bool::decode(bytes, cursor)?,
            });
        }

        let error_count = collection_count(bytes, cursor)?;
        let mut errors = Vec::with_capacity(error_count);
        for _ in 0..error_count {
            let path = decode_str_from_table(&table, bytes, cursor)?.to_owned();
            let line = usize::decode(bytes, cursor)?;
            let end_line = usize::decode(bytes, cursor)?.max(line);
            errors.push(Diagnostic {
                path,
                line,
                end_line,
                message: String::decode(bytes, cursor)?,
            });
        }

        let pending_flow_nodes = Vec::decode(bytes, cursor)?;
        let signal_count = collection_count(bytes, cursor)?;
        let mut syntax_attributes = std::collections::BTreeSet::new();
        for _ in 0..signal_count {
            syntax_attributes.insert(decode_str_from_table(&table, bytes, cursor)?.to_owned());
        }
        let fp_count = collection_count(bytes, cursor)?;
        let mut statement_fingerprints = Vec::with_capacity(fp_count);
        for _ in 0..fp_count {
            statement_fingerprints.push(CallableFingerprints {
                node_id: crate::models::SymbolNodeId::new(decode_str_from_table(
                    &table, bytes, cursor,
                )?),
                statements: Vec::decode(bytes, cursor)?,
            });
        }
        let mut facts = Facts {
            nodes,
            edges,
            references,
            docs,
            errors,
            pending_flow_nodes,
            activation_signals: crate::models::facts::FileActivationSignals { syntax_attributes },
            statement_fingerprints,
            ..Default::default()
        };

        let mut flows = FlowStore::default();
        let flow_count = collection_count(bytes, cursor)?;
        for _ in 0..flow_count {
            let owner = decode_str_from_table(&table, bytes, cursor)?.to_owned();
            let state = FlowState::decode(bytes, cursor)?;
            flows.restore_cache_entry(owner, Some(state), Vec::new(), false);
        }

        let uncertainty_count = collection_count(bytes, cursor)?;
        for _ in 0..uncertainty_count {
            let owner = decode_str_from_table(&table, bytes, cursor)?.to_owned();
            let uncertainties = Vec::<
                crate::semantic::types::framework_facts::NamedDefinitionUncertainty,
            >::decode(bytes, cursor)?;
            flows.restore_cache_entry(owner, None, uncertainties, false);
        }

        let fault_count = collection_count(bytes, cursor)?;
        for _ in 0..fault_count {
            let owner = decode_str_from_table(&table, bytes, cursor)?.to_owned();
            flows.restore_cache_entry(owner, None, Vec::new(), true);
        }

        let semantic_count = collection_count(bytes, cursor)?;
        for _ in 0..semantic_count {
            let index = usize::decode(bytes, cursor)?;
            let entry = SemanticEntry {
                owner: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                line: usize::decode(bytes, cursor)?,
                qualname: decode_str_from_table(&table, bytes, cursor)?.to_owned(),
                state: SemanticState::decode(bytes, cursor)?,
            };
            facts.semantic.restore_cache_entry(index, entry);
        }
        facts.semantic.mark_complete();
        Some(Self { facts, flows })
    }
}

#[cfg(test)]
mod tests {
    use crate::models::tags::{LanguageId, NodeKind};
    use crate::models::types::{Edge, Node, Reference};
    use crate::models::Facts;
    use crate::semantic::typed_facts::bundle::TypedFacts;

    fn node(path: &str, name: &str, kind: NodeKind) -> Node {
        Node {
            id: format!("{path}::{name}"),
            kind,
            name: name.into(),
            qualname: format!("{}.{name}", path.trim_end_matches(".py")),
            path: path.into(),
            line: 1,
            end_line: 2,
            is_test: false,
            language: LanguageId::Python,
            generated: false,
            details: serde_json::json!({"params": ["x"], "is_public": true}),
            native_semantic: None,
        }
    }

    /// Wire bytes of the string-table codec are pinned for empty, single-symbol, and multi-file bundles,
    /// and decoding them re-encodes to the same bytes.
    #[test]
    fn string_table_wire_bytes_are_stable_and_roundtrip() {
        let single = vec![node("a.py", "f", NodeKind::Function)];
        let multi = vec![
            node("a.py", "f", NodeKind::Function),
            node("b.py", "Svc", NodeKind::Class),
            node("b.py", "run", NodeKind::Method),
        ];
        for (nodes, expected) in [
            (
                Vec::new(),
                "9f29c62f404df7b56eea9f9af4c76a60594badf9f54d9e5ad0997d6f0aeb3421",
            ),
            (
                single,
                "f9bd850af250a182eafbe8f4c2436566056bc43cff208afa238341599b8d95ef",
            ),
            (
                multi,
                "d771cbd58497f94b5afaced9b4bfdd5d0ba15c63b0e32274d68a503e7f15483f",
            ),
        ] {
            let mut facts = Facts::default();
            for node in &nodes {
                facts.push_node(node.clone());
            }
            if let [first, .., last] = nodes.as_slice() {
                facts.push_edge(Edge {
                    src: last.id.clone(),
                    dst: first.id.clone(),
                    kind: "calls".into(),
                    path: last.path.clone(),
                    line: 2,
                    evidence: "f(x)".into(),
                    confidence: "exact".into(),
                    in_loop: false,
                });
                facts.push_reference(Reference::plain(&last.id, "f", "calls", 2, 4, None));
            }
            let mut bytes = Vec::new();
            TypedFacts::from_public(facts).encode_with_string_table(&mut bytes);
            assert_eq!(acdd_core::format::hash::sha256_hex(&bytes), expected);
            let decoded = TypedFacts::decode_with_string_table(&bytes, &mut 0).expect("decodes");
            let mut again = Vec::new();
            decoded.encode_with_string_table(&mut again);
            assert_eq!(again, bytes);
        }
    }
}
