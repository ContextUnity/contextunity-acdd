//! Wave-batched SQLite frontier loaders on [`PipelineDbSession`].

use super::pipeline_session::PipelineDbSession;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

type ModuleIdentity = (String, String, String);
type ImportEdgeRow = (usize, String, String);

impl PipelineDbSession {
    /// Load `(id, qualname, language)` module identities for all requested `paths` in one query.
    pub(crate) fn load_previous_module_identities(
        &self,
        paths: &[&str],
    ) -> Result<BTreeMap<String, ModuleIdentity>> {
        if paths.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.populate_temp_text_frontier("delta_frontier_text", paths.iter().copied())?;
        let mut st = self.connection.prepare_cached(
            "SELECT owner.path,n.id,n.qualname,n.language FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE owner.path IN(SELECT key FROM temp.delta_frontier_text) AND n.kind='module'",
        )?;
        let mut out = BTreeMap::new();
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ),
            ))
        })?;
        for row in rows {
            let (path, identity) = row?;
            out.entry(path).or_insert(identity);
        }
        Ok(out)
    }

    /// Load `local_facts` blobs for all requested `paths` keyed by path in one query.
    pub(crate) fn load_local_facts_blobs_for_paths(
        &self,
        paths: &[&str],
    ) -> Result<BTreeMap<String, Vec<u8>>> {
        if paths.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.populate_temp_text_frontier("delta_frontier_text", paths.iter().copied())?;
        Ok(self
            .load_frontier_local_facts_blobs()?
            .into_iter()
            .collect())
    }

    /// Load `(line, expression, target_kind)` import edges for all requested `(owner, upstream)` pairs.
    pub(crate) fn load_import_edges_for_owner_pairs(
        &self,
        pairs: &[(&str, &str)],
    ) -> Result<BTreeMap<(String, String), Vec<ImportEdgeRow>>> {
        if pairs.is_empty() {
            return Ok(BTreeMap::new());
        }
        let owners: BTreeSet<&str> = pairs.iter().map(|(owner, _)| *owner).collect();
        let upstreams: BTreeSet<&str> = pairs.iter().map(|(_, upstream)| *upstream).collect();
        let pair_set: BTreeSet<(&str, &str)> = pairs.iter().copied().collect();
        self.populate_temp_text_frontier("delta_frontier_text", owners)?;
        self.populate_temp_text_frontier("delta_frontier_text_2", upstreams)?;
        let mut statement = self.connection.prepare_cached(
            "SELECT DISTINCT owner.path,target_path.path,edge.line,evidence.evidence,target.kind FROM edge_occurrences edge JOIN nodes target ON target.node_hash=edge.dst_hash JOIN path_dictionary owner ON owner.path_id=edge.owner_id JOIN path_dictionary target_path ON target_path.path_id=target.path_id JOIN coverage_evidence evidence ON evidence.evidence_id=edge.evidence_id WHERE owner.path IN(SELECT key FROM temp.delta_frontier_text) AND target_path.path IN(SELECT key FROM temp.delta_frontier_text_2) AND edge.kind='imports'",
        )?;
        let mut out: BTreeMap<(String, String), Vec<ImportEdgeRow>> = BTreeMap::new();
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, usize>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        for row in rows {
            let (owner, upstream, line, evidence, target_kind) = row?;
            if pair_set.contains(&(owner.as_str(), upstream.as_str())) {
                out.entry((owner, upstream))
                    .or_default()
                    .push((line, evidence, target_kind));
            }
        }
        Ok(out)
    }
}
