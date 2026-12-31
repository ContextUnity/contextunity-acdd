use super::{
    batch::MultiValueBatch,
    ingest::{LocalFactsBatchWriter, StatementSkeletonsBatchWriter, STATEMENT_SKELETONS_INSERT},
    payload_store::PayloadStore,
    temp_table::TempTableGuard,
};
use crate::models::{
    tags::{LanguageId, NodeKind},
    FileEntry, Node,
};
use crate::store::{commitments as db_commitments, reader as db_reader};
use acdd_core::config::{self, Adapter};
use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    path::Path,
};

/// Opaque SQLite session handle owned by `store::writer` for indexing pipeline operations.
pub(crate) struct PipelineDbSession {
    pub(super) connection: Connection,
}

impl PipelineDbSession {
    /// Opens an existing admitted code-map database for delta indexing and reads the policy it was
    /// admitted under.
    pub fn open_admitted(db: &Path, root: &Path) -> Result<(Self, Adapter)> {
        let connection = db_reader::open(db, root)?;
        let adapter = db_reader::read_policy(root, &connection)?;
        Ok((Self { connection }, adapter))
    }

    pub(crate) fn from_connection(connection: Connection) -> Self {
        Self { connection }
    }

    pub(crate) fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    pub fn query_metadata_opt(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                row.get::<_, String>(0)
            })
            .optional()?)
    }

    pub fn query_metadata(&self, key: &str) -> Result<String> {
        Ok(self
            .connection
            .query_row("SELECT value FROM metadata WHERE key=?1", [key], |row| {
                row.get::<_, String>(0)
            })?)
    }

    pub fn inventory_snapshot(&self) -> Result<Vec<FileEntry>> {
        db_reader::inventory_snapshot(&self.connection)
    }

    pub fn skipped_files(&self) -> Result<Vec<crate::scanner::SkippedFile>> {
        db_reader::skipped_files(&self.connection)
    }

    pub fn begin_staging(
        &mut self,
        payload_spool_path: &Path,
        ram_budget: u64,
    ) -> Result<PipelineStagingSession<'_>> {
        let payload_store = PayloadStore::new(
            OpenOptions::new().write(true).open(payload_spool_path)?,
            ram_budget,
        );
        let transaction = self.connection.transaction()?;
        Ok(PipelineStagingSession {
            transaction,
            payload_store,
        })
    }

    pub fn finalize_and_close(self) -> Result<()> {
        checkpoint(&self.connection, true)?;
        let candidate_mode: String =
            self.connection
                .query_row("PRAGMA journal_mode=DELETE;", [], |r| r.get(0))?;
        anyhow::ensure!(
            candidate_mode.eq_ignore_ascii_case("delete"),
            "candidate database failed to finalize in DELETE journal mode (got '{candidate_mode}')"
        );
        self.connection.close().map_err(|(_, e)| e)?;
        Ok(())
    }

    pub fn ensure_temp_frontier_tables(&self) -> Result<TempFrontierTables<'_>> {
        let _write = TempFrontierWriteGuard::enter(&self.connection)?;
        if self.connection.is_autocommit() {
            let temp_store: i64 = self
                .connection
                .query_row("PRAGMA temp_store", [], |r| r.get(0))?;
            if temp_store != 2 {
                self.connection
                    .execute_batch("PRAGMA temp_store = MEMORY;")?;
            }
        }
        let mut tables = Vec::new();
        for (name, schema) in [
            ("delta_modified_paths", "(key TEXT PRIMARY KEY)"),
            ("delta_changed_resolution", "(key TEXT PRIMARY KEY)"),
            ("delta_frontier_text", "(key TEXT PRIMARY KEY)"),
            ("delta_frontier_text_2", "(key TEXT PRIMARY KEY)"),
            ("delta_frontier_int", "(key INTEGER PRIMARY KEY)"),
        ] {
            tables.push(TempTableGuard::new(&self.connection, name, schema)?);
        }
        Ok(TempFrontierTables {
            conn: &self.connection,
            tables: Some(tables),
        })
    }
}

impl PipelineDbSession {
    pub(crate) fn load_component_owners_map(&self) -> Result<BTreeMap<String, String>> {
        let mut st = self.connection.prepare(
        "SELECT path.path,owner.path FROM nodes n JOIN path_dictionary path ON path.path_id=n.path_id JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='component'",
    )?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_unmodified_module_owners(
        &self,
        modified: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        self.populate_temp_frontier("delta_modified_paths", modified.iter().map(String::as_str))?;
        let mut st = self.connection.prepare(
        "SELECT owner.path FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='module' AND owner.path NOT IN(SELECT key FROM temp.delta_modified_paths)",
    )?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_python_module_paths(&self) -> Result<Vec<(String, String)>> {
        let mut statement = self.connection.prepare(
        "SELECT owner.path,n.qualname FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='module' AND n.language='python'",
    )?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_route_include_details(&self) -> Result<Vec<(String, String)>> {
        let mut statement = self.connection.prepare(
        "SELECT owner.path,n.details FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='route' AND json_extract(n.details,'$.include_module') IS NOT NULL",
    )?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_old_semantic_keys(&self, seeds: &BTreeSet<String>) -> Result<Vec<String>> {
        self.populate_temp_frontier("delta_frontier_text", seeds.iter().map(String::as_str))?;
        let mut old = self.connection.prepare(
        "SELECT k.key FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash JOIN path_dictionary p ON p.path_id=s.owner_id WHERE s.kind_id=1 AND p.path IN(SELECT key FROM temp.delta_frontier_text) AND typeof(k.key)='text' AND k.key LIKE 'semantic:%'",
    )?;
        let rows = old
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_shared_owners_for_text_keys(
        &self,
        keys: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        self.populate_temp_frontier("delta_frontier_text", keys.iter().map(String::as_str))?;
        let mut owners = self.connection.prepare(
        "SELECT DISTINCT p.path FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash JOIN path_dictionary p ON p.path_id=s.owner_id WHERE s.kind_id=1 AND k.key IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
        let rows = owners
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    fn query_frontier_text_set(
        &self,
        keys: &BTreeSet<String>,
        sql: &str,
    ) -> Result<BTreeSet<String>> {
        if keys.is_empty() {
            return Ok(BTreeSet::new());
        }
        self.populate_temp_frontier("delta_frontier_text", keys.iter().map(String::as_str))?;
        self.collect_string_column(sql)
    }

    fn collect_string_column(&self, sql: &str) -> Result<BTreeSet<String>> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_persisted_possible_call_owners(
        &self,
        changed_paths: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>> {
        self.query_frontier_text_set(
            changed_paths,
            "SELECT DISTINCT owner.path FROM edge_occurrences candidate JOIN nodes target ON target.node_hash=candidate.dst_hash JOIN path_dictionary target_path ON target_path.path_id=target.path_id JOIN path_dictionary owner ON owner.path_id=candidate.owner_id WHERE candidate.kind='possible_calls' AND target_path.path IN(SELECT key FROM temp.delta_frontier_text)",
        )
    }

    fn collect_i64_column(&self, sql: &str) -> Result<BTreeSet<i64>> {
        let mut statement = self.connection.prepare(sql)?;
        let rows = statement
            .query_map([], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<BTreeSet<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_resolved_base_type_hashes(
        &self,
        base_refs: &BTreeSet<(String, String)>,
        language: &str,
    ) -> Result<BTreeSet<i64>> {
        if base_refs.is_empty() {
            return Ok(BTreeSet::new());
        }
        let names: BTreeSet<&str> = base_refs.iter().map(|(_, sym)| sym.as_str()).collect();
        self.populate_temp_frontier("delta_frontier_text_2", names)?;
        let mut st = self.connection.prepare(
            "SELECT n.node_hash, m.qualname, n.name FROM nodes n INDEXED BY idx_nodes_name JOIN nodes m ON m.path_id=n.path_id AND m.kind='module' WHERE n.name IN (SELECT key FROM temp.delta_frontier_text_2) AND n.kind IN ('class','interface') AND n.language=?1",
        )?;
        let mut out = BTreeSet::new();
        for row in st.query_map([language], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })? {
            let (hash, mod_qual, sym) = row?;
            let norm_mod = mod_qual.replace('/', ".");
            if base_refs.iter().any(|(ns, s)| {
                let norm_ns = ns.replace('/', ".");
                s == &sym && (norm_mod == norm_ns || norm_mod.ends_with(&format!(".{norm_ns}")))
            }) {
                out.insert(hash);
            }
        }
        Ok(out)
    }

    pub(crate) fn load_nominal_contract_hashes(
        &self,
        seed_ids: &BTreeSet<String>,
        resolved_base_hashes: &BTreeSet<i64>,
    ) -> Result<BTreeSet<i64>> {
        if seed_ids.is_empty() && resolved_base_hashes.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut seed_hashes = resolved_base_hashes.clone();
        if !seed_ids.is_empty() {
            self.populate_temp_frontier(
                "delta_frontier_text",
                seed_ids.iter().map(String::as_str),
            )?;
            seed_hashes.extend(self.collect_i64_column(
                "SELECT n.node_hash FROM nodes n WHERE n.id IN (SELECT key FROM temp.delta_frontier_text)",
            )?);
        }
        if seed_hashes.is_empty() {
            return Ok(BTreeSet::new());
        }
        self.populate_temp_frontier("delta_frontier_int", seed_hashes.iter().copied())?;
        self.collect_i64_column(
            "WITH RECURSIVE down(h) AS (SELECT key FROM temp.delta_frontier_int UNION SELECT e.src_hash FROM edges e JOIN down d ON d.h=e.dst_hash WHERE e.kind IN ('inherits','implements')), up(h) AS (SELECT h FROM down UNION SELECT e.dst_hash FROM edges e JOIN up u ON u.h=e.src_hash WHERE e.kind IN ('inherits','implements')) SELECT h FROM up",
        )
    }

    pub(crate) fn load_polymorphic_caller_owners(
        &self,
        contract_hashes: &BTreeSet<i64>,
    ) -> Result<BTreeSet<String>> {
        if contract_hashes.is_empty() {
            return Ok(BTreeSet::new());
        }
        self.populate_temp_frontier("delta_frontier_int", contract_hashes.iter().copied())?;
        self.collect_string_column(
            "SELECT DISTINCT owner.path FROM edges cont JOIN edges e ON e.dst_hash=cont.dst_hash AND e.kind IN ('calls','possible_calls','references') JOIN edge_occurrences occ ON occ.src_hash=e.src_hash AND occ.dst_hash=e.dst_hash AND occ.kind=e.kind JOIN path_dictionary owner ON owner.path_id=occ.owner_id WHERE cont.src_hash IN (SELECT key FROM temp.delta_frontier_int) AND cont.kind='contains'",
        )
    }

    pub(crate) fn load_structural_contract_candidates(
        &self,
        member_names: &BTreeSet<String>,
        language: &str,
        node_kinds: &[NodeKind],
        ref_token: Option<&str>,
    ) -> Result<Vec<(String, String, i64)>> {
        if member_names.is_empty() || node_kinds.is_empty() {
            return Ok(Vec::new());
        }
        let token_filter = if let Some(tok) = ref_token {
            let key_hash = crate::models::stable_hash64(tok);
            let owner_ids = self.collect_i64_column(&format!(
                "SELECT DISTINCT owner_id FROM shared_owners INDEXED BY idx_shared_owners_key WHERE kind_id = {} AND key_hash = {key_hash}",
                db_commitments::SharedOwnerKind::Reference as i64
            ))?;
            if owner_ids.is_empty() {
                return Ok(Vec::new());
            }
            self.populate_temp_frontier("delta_frontier_int", owner_ids)?;
            "AND c.path_id IN (SELECT key FROM temp.delta_frontier_int)"
        } else {
            ""
        };
        let kinds = node_kinds
            .iter()
            .map(|k| format!("'{}'", k.as_str()))
            .collect::<Vec<_>>()
            .join(",");
        self.populate_temp_frontier(
            "delta_frontier_text",
            member_names.iter().map(String::as_str),
        )?;
        let sql = format!(
            "WITH RECURSIVE down(h) AS ( \
                 SELECT cont.src_hash FROM nodes m INDEXED BY idx_nodes_name \
                 JOIN edges cont ON cont.dst_hash=m.node_hash AND cont.kind='contains' \
                 WHERE m.name IN (SELECT key FROM temp.delta_frontier_text) \
                 UNION \
                 SELECT e.src_hash FROM edges e JOIN down d ON d.h=e.dst_hash \
                 WHERE e.kind IN ('inherits','implements') \
             ), up(orig, h) AS ( \
                 SELECT c.node_hash, c.node_hash FROM down d \
                 JOIN nodes c ON c.node_hash=d.h \
                 WHERE c.kind IN ({kinds}) AND c.language=?1 {token_filter} \
                 UNION \
                 SELECT u.orig, e.dst_hash FROM edges e JOIN up u ON u.h=e.src_hash \
                 WHERE e.kind IN ('inherits','implements') \
             ) \
             SELECT DISTINCT p.path, c.id, u.h FROM up u \
             JOIN nodes c ON c.node_hash=u.orig \
             JOIN path_dictionary p ON p.path_id=c.path_id \
             WHERE EXISTS ( \
                 SELECT 1 FROM edges cont2 \
                 JOIN edges call ON call.dst_hash=cont2.dst_hash \
                 AND call.kind IN ('calls','possible_calls','references') \
                 WHERE cont2.src_hash=u.h AND cont2.kind='contains' \
             )"
        );
        let mut st = self.connection.prepare(&sql)?;
        let rows = st
            .query_map([language], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_nominal_candidate_files(
        &self,
        nominal_base_ids: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>> {
        if nominal_base_ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        self.populate_temp_frontier(
            "delta_frontier_text",
            nominal_base_ids.iter().map(String::as_str),
        )?;
        self.collect_string_column(
            "WITH RECURSIVE cand(h) AS (SELECT e.src_hash FROM edges e JOIN nodes b ON b.node_hash=e.dst_hash WHERE b.id IN (SELECT key FROM temp.delta_frontier_text) AND e.kind IN ('inherits','implements') UNION SELECT e.src_hash FROM edges e JOIN cand c ON c.h=e.dst_hash WHERE e.kind IN ('inherits','implements')) SELECT DISTINCT p.path FROM cand c JOIN nodes n ON n.node_hash=c.h JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.kind IN ('class','interface')",
        )
    }

    pub(crate) fn load_ancestor_member_names(
        &self,
        seed_hashes: &BTreeSet<i64>,
    ) -> Result<BTreeSet<String>> {
        if seed_hashes.is_empty() {
            return Ok(BTreeSet::new());
        }
        self.populate_temp_frontier("delta_frontier_int", seed_hashes.iter().copied())?;
        self.collect_string_column(
            "WITH RECURSIVE up(h) AS (SELECT key FROM temp.delta_frontier_int UNION SELECT e.dst_hash FROM edges e JOIN up u ON u.h=e.src_hash WHERE e.kind IN ('inherits','implements')) SELECT DISTINCT m.name FROM up JOIN edges cont ON cont.src_hash=up.h AND cont.kind='contains' JOIN nodes m ON m.node_hash=cont.dst_hash",
        )
    }

    pub(crate) fn load_structural_candidate_files(
        &self,
        contracts: &[(String, BTreeSet<String>, BTreeSet<String>)],
    ) -> Result<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for (lang, callable_names, fallback_names) in contracts {
            let search = if !callable_names.is_empty() {
                (callable_names, "kind IN ('method','function')")
            } else {
                (
                    fallback_names,
                    "kind IN ('method','function','field','property','variable')",
                )
            };
            if search.0.is_empty() {
                continue;
            }
            self.populate_temp_frontier(
                "delta_frontier_text",
                search.0.iter().map(String::as_str),
            )?;
            let rarest: Option<String> = self
                .connection
                .query_row(
                    &format!(
                        "SELECT name FROM nodes INDEXED BY idx_nodes_name \
                         WHERE name IN (SELECT key FROM temp.delta_frontier_text) \
                         AND language=?1 AND {} \
                         GROUP BY name ORDER BY COUNT(*) ASC, name ASC LIMIT 1",
                        search.1
                    ),
                    [lang],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(rarest) = rarest else {
                continue;
            };
            let mut st = self.connection.prepare(
                "WITH RECURSIVE down(h) AS ( \
                     SELECT cont.src_hash FROM nodes m INDEXED BY idx_nodes_name \
                     JOIN edges cont ON cont.dst_hash=m.node_hash AND cont.kind='contains' \
                     JOIN nodes c ON c.node_hash=cont.src_hash \
                     WHERE m.name=?1 AND c.kind IN ('class','interface') AND c.language=?2 \
                     UNION \
                     SELECT e.src_hash FROM edges e JOIN down d ON d.h=e.dst_hash \
                     WHERE e.kind IN ('inherits','implements') \
                 ), up(h) AS ( \
                     SELECT h FROM down \
                     UNION \
                     SELECT e.dst_hash FROM edges e JOIN up u ON u.h=e.src_hash \
                     WHERE e.kind IN ('inherits','implements') \
                 ) \
                 SELECT DISTINCT p.path FROM up JOIN nodes n ON n.node_hash=up.h \
                 JOIN path_dictionary p ON p.path_id=n.path_id \
                 WHERE n.kind IN ('class','interface')",
            )?;
            for row in st.query_map([rarest.as_str(), lang.as_str()], |r| r.get::<_, String>(0))? {
                out.insert(row?);
            }
        }
        Ok(out)
    }

    pub(crate) fn load_unchanged_trait_dispatch_owners(
        &self,
        implementation_methods: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>> {
        self.query_frontier_text_set(

        implementation_methods,
        &format!("SELECT DISTINCT owner.path FROM edge_occurrences call JOIN nodes declaration ON declaration.node_hash=call.dst_hash JOIN path_dictionary owner ON owner.path_id=call.owner_id WHERE call.kind='calls' AND declaration.kind='method' AND declaration.name IN(SELECT key FROM temp.delta_frontier_text) AND EXISTS(SELECT 1 FROM resolution_coverage coverage JOIN coverage_expressions expression ON expression.expression_id=coverage.expression_id WHERE coverage.path_id=call.owner_id AND coverage.line=call.line AND expression.expression='{}')", acdd_core::contracts::facts::TRAIT_OBJECT_DISPATCH_MARKER),
    )
    }

    pub(crate) fn load_frontier_local_facts_only_blobs(
        &self,
        paths: &[&str],
    ) -> Result<Vec<Vec<u8>>> {
        self.populate_temp_frontier("delta_frontier_text", paths.iter().copied())?;
        let mut st = self.connection.prepare(
        "SELECT facts_blob FROM local_facts WHERE path IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
        let rows = st
            .query_map([], |row| row.get::<_, Vec<u8>>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_module_exports_names(
        &self,
        providers: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        self.populate_temp_frontier("delta_frontier_text", providers.iter().map(String::as_str))?;
        let mut st = self.connection.prepare(
        "SELECT json_extract(binding.value,'$.name'),json_extract(binding.value,'$.local') FROM path_dictionary p JOIN nodes n INDEXED BY idx_nodes_path ON n.path_id=p.path_id JOIN json_each(n.details,'$.exports') binding WHERE p.path IN(SELECT key FROM temp.delta_frontier_text) AND n.kind='module'",
    )?;
        let mut names = Vec::new();
        for row in st.query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        })? {
            let (public, local) = row?;
            names.extend(public.into_iter().chain(local));
        }
        Ok(names)
    }

    pub(crate) fn load_changed_resolution_symbols(
        &self,
        changed_resolution: &BTreeSet<String>,
    ) -> Result<Vec<(String, String, String, String)>> {
        self.populate_temp_frontier(
            "delta_changed_resolution",
            changed_resolution.iter().map(String::as_str),
        )?;
        if changed_resolution.is_empty() {
            return Ok(Vec::new());
        }
        let mut st = self.connection.prepare(
        "SELECT owner.path,n.name,n.qualname,n.kind FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE owner.path IN(SELECT key FROM temp.delta_changed_resolution)",
    )?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_dependency_owners_for_changed_resolution(&self) -> Result<Vec<String>> {
        let mut st = self.connection.prepare(
        "SELECT p.path FROM dependencies d JOIN path_dictionary p ON p.path_id=d.owner_id WHERE d.target_hash IN(SELECT path_hash FROM files WHERE path IN(SELECT key FROM temp.delta_changed_resolution))",
    )?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_shared_owners_for_names(
        &self,
        names: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        self.populate_temp_frontier(
            "delta_frontier_int",
            names.iter().map(|name| crate::models::stable_hash64(name)),
        )?;
        self.populate_temp_frontier("delta_frontier_text", names.iter().map(String::as_str))?;
        let mut st = self.connection.prepare(
        "SELECT p.path FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash LEFT JOIN nodes key_node ON typeof(k.key)='integer' AND key_node.node_id=k.key JOIN path_dictionary p ON p.path_id=s.owner_id WHERE s.kind_id=1 AND s.key_hash IN(SELECT key FROM temp.delta_frontier_int) AND (CASE WHEN typeof(k.key)='integer' THEN key_node.qualname ELSE k.key END) IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_rendered_targets(&self, providers: &[&str]) -> Result<Vec<String>> {
        self.populate_temp_frontier("delta_frontier_text", providers.iter().copied())?;
        let mut old_targets = self.connection.prepare(
        "SELECT DISTINCT f.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id JOIN files f ON f.path_hash=d.target_hash WHERE d.kind='renders' AND owner.path IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
        let rows = old_targets
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_modified_template_loader_roots(&self) -> Result<Vec<(String, String)>> {
        let mut st = self.connection.prepare(
        "SELECT p.path,n.name FROM path_dictionary p JOIN nodes n ON n.path_id=p.path_id WHERE p.path IN(SELECT key FROM temp.delta_modified_paths) AND n.kind='template_loader_root'",
    )?;
        let rows = st
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_template_loader_providers_by_roots(
        &self,
        roots: &BTreeSet<String>,
    ) -> Result<Vec<String>> {
        self.populate_temp_frontier("delta_frontier_text", roots.iter().map(String::as_str))?;
        let mut st = self.connection.prepare(
        "SELECT DISTINCT p.path FROM nodes n INDEXED BY idx_nodes_name JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.name IN(SELECT key FROM temp.delta_frontier_text) AND n.kind='template_loader_root'",
    )?;
        let rows = st
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_route_catalog(&self) -> Result<Vec<Node>> {
        let mut routes = self.connection.prepare(
        "SELECT n.id,n.name,n.qualname,p.path,n.line,n.end_line,n.is_test,n.language,n.generated,n.details FROM nodes n INDEXED BY idx_nodes_kind JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.kind='route'",
    )?;
        let selected = routes
            .query_map([], |row| {
                let details: String = row.get(9)?;
                Ok(Node {
                    native_semantic: None,
                    id: row.get(0)?,
                    kind: NodeKind::Route,
                    name: row.get(1)?,
                    qualname: row.get(2)?,
                    path: row.get(3)?,
                    line: row.get(4)?,
                    end_line: row.get(5)?,
                    is_test: row.get(6)?,
                    language: LanguageId::parse(&row.get::<_, String>(7)?)
                        .ok_or(rusqlite::Error::InvalidQuery)?,
                    generated: row.get(8)?,
                    details: serde_json::from_str(&details).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            9,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(selected)
    }

    pub(crate) fn load_node_search_matches(
        &self,
        terms: &[String],
    ) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        let mut st = self.connection.prepare(
        "SELECT n.id,n.qualname FROM node_search s JOIN nodes n ON n.node_hash=s.rowid WHERE node_search MATCH ?1",
    )?;
        for chunk in terms.chunks(32) {
            let query = chunk
                .iter()
                .map(|term| format!("\"{term}\""))
                .collect::<Vec<_>>()
                .join(" OR ");
            for row in st.query_map([query], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })? {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub(crate) fn load_dotted_qualnames(&self) -> Result<Vec<(String, String)>> {
        let mut st = self
            .connection
            .prepare("SELECT id,qualname FROM nodes WHERE instr(qualname,'.')>0")?;
        let rows = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub(crate) fn load_hydration_candidate_nodes(
        &self,
        tokens: &BTreeSet<String>,
        suffix_ids: &BTreeSet<String>,
    ) -> Result<Vec<(Node, bool)>> {
        self.populate_temp_frontier("delta_frontier_text", tokens.iter().map(String::as_str))?;
        self.populate_temp_frontier(
            "delta_frontier_text_2",
            suffix_ids.iter().map(String::as_str),
        )?;
        let sql = "SELECT n.id,n.kind,n.name,n.qualname,p.path,n.line,n.end_line,n.is_test,n.language,n.generated,n.details,EXISTS(SELECT 1 FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash WHERE s.kind_id=2 AND s.key_hash=n.node_hash AND k.key=n.id) FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.id IN(SELECT id FROM nodes WHERE kind='module' UNION SELECT id FROM nodes WHERE name IN(SELECT key FROM temp.delta_frontier_text) UNION SELECT id FROM nodes WHERE qualname IN(SELECT key FROM temp.delta_frontier_text) UNION SELECT n2.id FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash JOIN nodes n2 ON n2.node_hash=s.key_hash AND n2.id=k.key WHERE s.kind_id=2 UNION SELECT key FROM temp.delta_frontier_text_2)";
        let mut st = self.connection.prepare(sql)?;
        let rows = st
            .query_map([], |r| {
                let node = Node {
                    native_semantic: None,
                    id: r.get(0)?,
                    kind: NodeKind::parse(&r.get::<_, String>(1)?)
                        .ok_or(rusqlite::Error::InvalidQuery)?,
                    name: r.get(2)?,
                    qualname: r.get(3)?,
                    path: r.get(4)?,
                    line: r.get(5)?,
                    end_line: r.get(6)?,
                    is_test: r.get(7)?,
                    language: LanguageId::parse(&r.get::<_, String>(8)?)
                        .ok_or(rusqlite::Error::InvalidQuery)?,
                    generated: r.get(9)?,
                    details: serde_json::from_str(&r.get::<_, String>(10)?).map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            10,
                            rusqlite::types::Type::Text,
                            Box::new(error),
                        )
                    })?,
                };
                let is_shared_owner: bool = r.get(11)?;
                Ok((node, is_shared_owner))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }
}

/// Active SQLite staging transaction + payload spool for cold extraction.
pub struct PipelineStagingSession<'a> {
    transaction: rusqlite::Transaction<'a>,
    payload_store: PayloadStore,
}

impl<'a> PipelineStagingSession<'a> {
    pub(crate) fn consume_and_commit<F>(
        mut self,
        entries: &mut Vec<FileEntry>,
        mut drive: F,
    ) -> Result<()>
    where
        F: FnMut(
            &mut Vec<FileEntry>,
            &mut LocalFactsBatchWriter<'_>,
            &mut StatementSkeletonsBatchWriter<'_>,
            &mut PayloadStore,
        ) -> Result<bool>,
    {
        let mut local_facts_writer = LocalFactsBatchWriter::new(&self.transaction, false)?;
        let mut skeletons_writer = StatementSkeletonsBatchWriter {
            rows: MultiValueBatch::new(&self.transaction, STATEMENT_SKELETONS_INSERT)?,
        };
        let should_commit = drive(
            entries,
            &mut local_facts_writer,
            &mut skeletons_writer,
            &mut self.payload_store,
        )?;
        if !should_commit {
            drop(skeletons_writer);
            drop(local_facts_writer);
            self.transaction.rollback()?;
            return Ok(());
        }
        local_facts_writer.flush()?;
        drop(local_facts_writer);
        skeletons_writer.flush()?;
        drop(skeletons_writer);
        self.payload_store.flush()?;
        entries.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        {
            let mut statement = self
                .transaction
                .prepare_cached("INSERT INTO source_inventory VALUES(?1,?2,?3,?4)")?;
            let status = acdd_core::contracts::facts::FileStatus::Indexed.as_str();
            for file in entries.iter() {
                statement.execute(params![
                    file.path,
                    status,
                    file.digest,
                    i64::try_from(file.bytes)?
                ])?;
            }
        }
        self.transaction.commit()?;
        Ok(())
    }
}

pub(super) struct TempFrontierWriteGuard<'a> {
    conn: &'a Connection,
    restore_query_only: bool,
}

impl<'a> TempFrontierWriteGuard<'a> {
    pub(super) fn enter(conn: &'a Connection) -> Result<Self> {
        let restore_query_only: bool = conn.query_row("PRAGMA query_only", [], |r| r.get(0))?;
        if restore_query_only {
            conn.execute_batch("PRAGMA query_only = OFF;")?;
        }
        Ok(Self {
            conn,
            restore_query_only,
        })
    }
}

impl Drop for TempFrontierWriteGuard<'_> {
    fn drop(&mut self) {
        if self.restore_query_only {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "Drop cannot propagate; a failed restore only leaves this session connection writable"
            )]
            // allow-discard: Drop cannot propagate; query_only restore failure cannot unwind
            let _ = self.conn.execute_batch("PRAGMA query_only = ON;");
        }
    }
}

/// Guarded temporary frontier tables for delta invalidation queries.
pub(crate) struct TempFrontierTables<'a> {
    conn: &'a Connection,
    tables: Option<Vec<TempTableGuard<'a>>>,
}

impl Drop for TempFrontierTables<'_> {
    fn drop(&mut self) {
        // allow-discard: Drop cannot propagate; temp tables drop with connection
        if let Ok(_write) = TempFrontierWriteGuard::enter(self.conn) {
            drop(self.tables.take());
        }
    }
}

/// Checkpoints all WAL frames, rejecting busy or incomplete results.
pub fn checkpoint(conn: &Connection, truncate: bool) -> Result<()> {
    let mode = if truncate { "TRUNCATE" } else { "PASSIVE" };
    let (busy, log, done): (i64, i64, i64) =
        conn.query_row(&format!("PRAGMA wal_checkpoint({mode})"), [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    if busy != 0 || !((log == -1 && done == -1) || (log >= 0 && done == log)) {
        bail!("WAL checkpoint {mode} incomplete: busy={busy}, log={log}, checkpointed={done}");
    }
    Ok(())
}
pub(crate) fn verify_candidate_database(path: &Path) -> Result<()> {
    let candidate = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .context("candidate database failed integrity check")?;
    let integrity: String = candidate
        .query_row("PRAGMA integrity_check(sqlite_schema)", [], |r| r.get(0))
        .context("candidate database failed integrity check")?;
    let page_count: i64 = candidate
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .context("candidate database failed integrity check")?;
    if integrity != "ok" || page_count <= 0 {
        bail!("candidate database failed integrity check: {integrity}");
    }
    candidate.close().map_err(|(_, e)| e)?;
    Ok(())
}

pub(crate) fn checkpoint_existing_delete_mode(output: &Path) -> Result<()> {
    let open_path = acdd_core::fs::database_path::confined_database_open_path(output)?;
    let connection = Connection::open_with_flags(
        open_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    checkpoint(&connection, true)?;
    #[expect(
        clippy::let_underscore_must_use,
        reason = "rollback-journal mode is a best-effort courtesy after the checkpoint already persisted all data"
    )]
    // allow-discard: rollback-journal mode switch is optional after successful checkpoint
    let _ = connection.query_row("PRAGMA journal_mode=DELETE;", [], |_| Ok(()));
    connection.close().map_err(|(_, err)| err)?;
    Ok(())
}

pub(crate) fn is_task_database(output_abs: &Path) -> Result<bool> {
    let conn = db_reader::open_raw_confined_readonly(output_abs)?;
    let is_task_db = conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM sqlite_schema
            WHERE type='table' AND name IN (
                'tasks', 'task_gates', 'task_claims', 'task_subtasks',
                'task_blackboard', 'task_findings', 'task_submissions',
                'task_revisions', 'task_store_metadata',
                'runs', 'gate_nodes', 'task_dependencies', 'subtasks',
                'gate_claims', 'gate_traces', 'gate_artifacts',
                'blackboard', 'run_tombstones'
            )
        )",
        [],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(is_task_db)
}

pub(crate) fn probe_schema_and_adapter(
    db: &Path,
    root: &Path,
    expected_schema_version: u32,
) -> Result<(bool, Option<std::path::PathBuf>)> {
    let probe = db_reader::open_raw_confined_readonly(db)?;
    let schema_compatible = probe
        .query_row(
            "SELECT value FROM metadata WHERE key='schema_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .as_deref()
        .is_some_and(|raw| {
            crate::store::schema::schema_version_matches(raw, expected_schema_version)
        });
    let raw_policy: Option<String> = probe
        .query_row(
            "SELECT value FROM metadata WHERE key='adapter'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let adapter_path = raw_policy
        .map(|raw| {
            let value: Value = serde_json::from_str(&raw)?;
            Ok::<_, anyhow::Error>(config::persisted_adapter_path(root, &value)?)
        })
        .transpose()?
        .flatten();
    Ok((schema_compatible, adapter_path))
}

pub(crate) fn verify_rollback_receipt(db: &Path, expected: &str) -> Result<()> {
    let conn = db_reader::open_raw_confined_readonly(db)?;
    let seal: String = conn.query_row(
        "SELECT value FROM metadata WHERE key='output_root'",
        [],
        |row| row.get(0),
    )?;
    anyhow::ensure!(seal == expected, "rollback output root changed");
    db_commitments::verify(&conn)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};

    #[test]
    fn ensure_temp_frontier_tables_propagates_temp_store_pragma_failure() {
        let conn = Connection::open_in_memory().unwrap();
        conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
            AuthAction::Pragma { pragma_name, .. }
                if pragma_name.eq_ignore_ascii_case("temp_store") =>
            {
                Authorization::Deny
            }
            _ => Authorization::Allow,
        }));
        let session = PipelineDbSession::from_connection(conn);
        let err = session
            .ensure_temp_frontier_tables()
            .err()
            .expect("denied temp_store PRAGMA must propagate SQLite error");
        assert!(
            err.to_string().to_ascii_lowercase().contains("authorized"),
            "unexpected error for denied PRAGMA temp_store: {err:#}"
        );
    }
}
