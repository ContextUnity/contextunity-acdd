use super::fts5_fastpath::fts_digest;
use super::fts5_fastpath::FTS;
use super::leaf_store::{batch_insert_commitments_with_paths, root};
use super::metadata::{write_metadata, MetadataKey};
use crate::store::commitments::core::{aggregate_domain_digest, ALGORITHM, DOMAINS};
use crate::store::writer::dictionary::PathDictionaryCache;
use anyhow::{Context, Result};
use rusqlite::{params, Connection, TransactionBehavior};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct SnapshotTimings {
    pub(crate) logical_domains_ms: f64,
    pub(crate) install_ms: f64,
}

/// Runs `write` in one transaction while computing the FTS commitment digests,
/// independently from the logical table leaves. `write` must not touch FTS tables.
///
/// Large on-disk candidates digest on private readers concurrently with `write`.
/// `cache_spill=OFF` keeps the writer from needing an exclusive lock before the
/// readers have joined, which is also when the transaction commits.
pub(crate) fn fts_commitment_digests(
    conn: &mut Connection,
    write: impl FnOnce(&Connection) -> Result<()>,
) -> Result<BTreeMap<&'static str, String>> {
    anyhow::ensure!(
        conn.is_autocommit(),
        "FTS sealing requires committed ingestion"
    );
    let workers = rayon::current_num_threads().min(FTS.len()).min(4);
    let candidate = conn
        .path()
        .filter(|path| !path.is_empty())
        .map(str::to_owned);
    let large: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM nodes LIMIT 1 OFFSET 8191)",
        [],
        |row| row.get(0),
    )?;
    if let Some(candidate) = candidate.filter(|_| workers >= 2 && large) {
        conn.execute_batch("PRAGMA cache_spill=OFF;")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // The cold writer owns this private candidate: readers see its committed
        // FTS tables until the scope has joined and `write` is committed.
        let (written, results) = std::thread::scope(|scope| {
            let candidate = Path::new(&candidate);
            let handles: Vec<_> = (0..workers)
                .map(|worker| {
                    scope.spawn(move || -> Result<Vec<_>> {
                        // Opens with `busy_timeout`; one deferred snapshot spans its domains.
                        let reader = crate::store::reader::open_raw_confined_readonly(candidate)?;
                        let snapshot = reader.unchecked_transaction()?;
                        // Keep adjacent posting/config pairs together with two
                        // workers, so the two posting streams run independently.
                        let digests = FTS
                            [worker * FTS.len() / workers..(worker + 1) * FTS.len() / workers]
                            .iter()
                            .map(|&(table, order_by)| {
                                Ok((table, fts_digest(&snapshot, table, order_by)?))
                            })
                            .collect::<Result<Vec<_>>>()?;
                        snapshot.commit()?;
                        Ok(digests)
                    })
                })
                .collect();
            let written = write(&tx);
            // Join every worker even if an earlier worker fails or panics.
            let results = handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .map_err(|_| anyhow::anyhow!("FTS digest worker panicked"))?
                })
                .collect::<Vec<_>>();
            (written, results)
        });
        written?;
        let mut digests = BTreeMap::new();
        for result in results {
            digests.extend(result?);
        }
        tx.commit()?;
        conn.execute_batch("PRAGMA cache_spill=ON;")?;
        return Ok(digests);
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    write(&tx)?;
    tx.commit()?;
    let mut digests = BTreeMap::new();
    for &(table, order_by) in FTS {
        digests.insert(table, fts_digest(conn, table, order_by)?);
    }
    Ok(digests)
}

/// Seal logical owner leaves produced from the post-linking in-memory projection.
/// FTS commitments remain sourced from their SQLite virtual tables.
pub(crate) fn seal_snapshot_from_projection(
    conn: &Connection,
    mut logical: BTreeMap<&'static str, BTreeMap<String, String>>,
    mut fts_digests: BTreeMap<&'static str, String>,
) -> Result<(String, SnapshotTimings)> {
    anyhow::ensure!(
        conn.is_autocommit(),
        "snapshot sealing requires committed ingestion"
    );
    let mut domains = Vec::with_capacity(DOMAINS.len() + FTS.len());
    let logical_started = Instant::now();
    for &table in DOMAINS {
        let entries = logical
            .remove(table)
            .with_context(|| format!("in-memory projection is missing domain {table}"))?;
        domains.push(DomainCommitment {
            table,
            digest: aggregate_domain_digest(table, &entries),
            entries: Some(entries),
        });
    }
    let logical_domains_ms = logical_started.elapsed().as_secs_f64() * 1000.;
    anyhow::ensure!(
        logical.is_empty(),
        "in-memory projection contains an unknown logical domain"
    );
    for &(table, _) in FTS {
        let digest = fts_digests
            .remove(table)
            .with_context(|| format!("precomputed FTS commitments are missing domain {table}"))?;
        domains.push(DomainCommitment {
            table,
            entries: None,
            digest,
        });
    }
    anyhow::ensure!(
        fts_digests.is_empty(),
        "precomputed FTS commitments contain an unknown domain"
    );
    let install_started = Instant::now();
    let root = install_snapshot(conn, SnapshotCommitments { domains })?;
    let install_ms = install_started.elapsed().as_secs_f64() * 1000.;
    Ok((
        root,
        SnapshotTimings {
            logical_domains_ms,
            install_ms,
        },
    ))
}

struct DomainCommitment {
    table: &'static str,
    entries: Option<BTreeMap<String, String>>,
    digest: String,
}

struct SnapshotCommitments {
    domains: Vec<DomainCommitment>,
}

fn install_snapshot(conn: &Connection, snapshot: SnapshotCommitments) -> Result<String> {
    anyhow::ensure!(
        conn.is_autocommit(),
        "snapshot installation requires committed indexes"
    );
    let tx = conn.unchecked_transaction()?;
    write_metadata(&tx, MetadataKey::CommitmentAlgorithm, ALGORITHM)?;
    tx.execute("DELETE FROM domain_commitments", [])?;
    let mut paths = PathDictionaryCache::new();
    paths.load_from_db(&tx)?;
    for DomainCommitment {
        table,
        entries,
        digest,
    } in snapshot.domains
    {
        if let Some(entries) = entries {
            batch_insert_commitments_with_paths(&tx, table, &entries, &mut paths)?;
        }
        tx.execute(
            "INSERT INTO domain_commitments VALUES(?1,0,unhex(?2))",
            params![table, digest],
        )?;
    }
    let root = root(&tx)?;
    write_metadata(&tx, MetadataKey::OutputRoot, &root)?;
    tx.commit()?;
    Ok(root)
}
