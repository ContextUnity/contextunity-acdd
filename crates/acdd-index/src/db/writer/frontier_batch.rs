//! Wave-batched SQLite frontier loaders on [`PipelineDbSession`].

use super::pipeline_session::{PipelineDbSession, TempFrontierWriteGuard};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

type ModuleIdentity = (String, String, String);
type ImportEdgeRow = (usize, String, String);

fn populate_temp_frontier_conn<T: rusqlite::ToSql>(
    conn: &Connection,
    table: &str,
    values: impl IntoIterator<Item = T>,
) -> Result<()> {
    let _guard = TempFrontierWriteGuard::enter(conn)?;
    conn.execute_batch(&format!("DELETE FROM temp.{table};"))?;
    let mut stmt = conn.prepare_cached(&format!(
        "INSERT OR IGNORE INTO temp.{table}(key) VALUES(?1)"
    ))?;
    for value in values {
        stmt.execute([value])?;
    }
    Ok(())
}

pub(crate) enum FrontierDependencyQuery {
    ImportingOwners,
    HtmlIncludeTargets,
}

#[derive(Clone, Copy)]
pub(crate) enum HtmlDependentKind {
    Renders,
    Includes,
}

impl HtmlDependentKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Renders => "renders",
            Self::Includes => "includes",
        }
    }
}

impl PipelineDbSession {
    pub fn populate_temp_frontier<T: rusqlite::ToSql>(
        &self,
        table: &str,
        values: impl IntoIterator<Item = T>,
    ) -> Result<()> {
        populate_temp_frontier_conn(&self.connection, table, values)
    }

    pub(crate) fn query_named_domain_owners(
        &self,
        selectors: &[(String, String, String, bool)],
        mut on_match: impl FnMut(String, String, String, bool),
    ) -> Result<()> {
        if selectors.is_empty() {
            return Ok(());
        }
        let payload: Vec<serde_json::Value> = selectors
            .iter()
            .enumerate()
            .map(|(i, (_, domain, key, _))| {
                serde_json::json!([
                    i,
                    crate::models::stable_hash64(domain),
                    domain,
                    key,
                    crate::models::stable_hash64(key),
                    crate::models::stable_hash64(""),
                ])
            })
            .collect();
        let payload_json = serde_json::to_string(&payload)?;
        let mut query = self.connection.prepare_cached(
            "WITH req(idx, d_hash, domain, key_str, k_hash, empty_hash) AS ( \
                SELECT CAST(json_extract(value, '$[0]') AS INTEGER), \
                       CAST(json_extract(value, '$[1]') AS INTEGER), \
                       json_extract(value, '$[2]'), \
                       json_extract(value, '$[3]'), \
                       CAST(json_extract(value, '$[4]') AS INTEGER), \
                       CAST(json_extract(value, '$[5]') AS INTEGER) \
                FROM json_each(?1) \
            ) \
            SELECT DISTINCT req.idx, p.path \
            FROM req \
            JOIN shared_owners domain ON domain.kind_id = 1 AND domain.key_hash = req.d_hash \
            JOIN shared_keys dk ON dk.key_hash = domain.key_hash AND dk.key = req.domain \
            JOIN path_dictionary p ON p.path_id = domain.owner_id \
            WHERE req.key_str = '' OR EXISTS ( \
                SELECT 1 FROM shared_owners key_owner \
                JOIN shared_keys kk ON kk.key_hash = key_owner.key_hash \
                WHERE key_owner.owner_id = domain.owner_id \
                  AND key_owner.kind_id = 1 \
                  AND key_owner.key_hash IN (req.k_hash, req.empty_hash) \
                  AND kk.key IN (req.key_str, '') \
            ) \
            ORDER BY req.idx",
        )?;
        for row in query.query_map([&payload_json], |row| {
            Ok((row.get::<_, usize>(0)?, row.get::<_, String>(1)?))
        })? {
            let (idx, path) = row?;
            let (owner, domain, _, definition) = &selectors[idx];
            on_match(path, owner.clone(), domain.clone(), *definition);
        }
        Ok(())
    }

    fn query_frontier_text_pairs(
        &self,
        keys: &BTreeSet<String>,
        sql: &str,
    ) -> Result<Vec<(String, String)>> {
        self.populate_temp_frontier("delta_frontier_text", keys.iter().map(String::as_str))?;
        let mut stmt = self.connection.prepare_cached(sql)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn load_frontier_local_facts_blobs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let mut st = self.connection.prepare(
            "SELECT path,facts_blob FROM local_facts WHERE path IN(SELECT key FROM temp.delta_frontier_text)",
        )?;
        let rows = st
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_frontier_dependency_pairs(
        &self,
        query: FrontierDependencyQuery,
        frontier: &BTreeSet<String>,
    ) -> Result<Vec<(String, String)>> {
        let sql = match query {
            FrontierDependencyQuery::ImportingOwners => {
                "SELECT DISTINCT owner.path,target.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id JOIN files target ON target.path_hash=d.target_hash WHERE d.kind='imports' AND target.path IN(SELECT key FROM temp.delta_frontier_text)"
            }
            FrontierDependencyQuery::HtmlIncludeTargets => {
                "SELECT owner.path,f.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id JOIN files f ON f.path_hash=d.target_hash WHERE d.kind='includes' AND owner.path IN(SELECT key FROM temp.delta_frontier_text)"
            }
        };
        self.query_frontier_text_pairs(frontier, sql)
    }

    pub(crate) fn load_html_dependents_by_kind(
        &self,
        kind: HtmlDependentKind,
        target_hashes: impl IntoIterator<Item = i64>,
    ) -> Result<Vec<(String, String, i64)>> {
        self.populate_temp_frontier("delta_frontier_int", target_hashes)?;
        let mut incoming = self.connection.prepare_cached(
            "SELECT DISTINCT owner.path, d.symbol, d.target_hash FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id WHERE d.kind=?1 AND d.target_hash IN(SELECT key FROM temp.delta_frontier_int)",
        )?;
        let rows = incoming
            .query_map([kind.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Load `(id, qualname, language)` module identities for all requested `paths` in one query.
    pub(crate) fn load_previous_module_identities(
        &self,
        paths: &[&str],
    ) -> Result<BTreeMap<String, ModuleIdentity>> {
        if paths.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.populate_temp_frontier("delta_frontier_text", paths.iter().copied())?;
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
        self.populate_temp_frontier("delta_frontier_text", owners)?;
        self.populate_temp_frontier("delta_frontier_text_2", upstreams)?;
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
