//! Bounded Git co-change analyzer over `code-map.sqlite` and `acdd_core::git`.

use super::common::{page_slice, path_in_scope};
use crate::store::{
    commitments::{MetadataKey, MAX_QUERY_RESULT_BYTES},
    lattice::{view::BudgetCheck, AnalyzeLattice},
    paging,
    reader::selectors::strip_selector_uri_prefix,
    source::PathExposureFilter,
};
use acdd_core::{
    config, git,
    path_policy::WorkspacePathPolicy,
    ports::code_client::analyze::{CochangeAnalyzeView, CochangePairView, CochangeSummaryView},
    response::{QueryOptions, MAX_PAGE_SIZE},
};
use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::Path,
};

const MAX_COCHANGE_COMMITS: usize = 200;
const MAX_COCHANGE_FILES_PER_COMMIT: usize = 30;
const MAX_COCHANGE_LOG_BYTES: usize = MAX_QUERY_RESULT_BYTES;

fn cochange_fingerprint(
    graph_generation: &str,
    head_oid: Option<&str>,
    base: Option<&str>,
    base_oid: Option<&str>,
    scope: &str,
    policy_fingerprint: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"acdd-analyze-cochange-v2");
    for part in [
        graph_generation,
        head_oid.unwrap_or(""),
        base.unwrap_or(""),
        base_oid.unwrap_or(""),
        scope,
        policy_fingerprint,
    ] {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hex::encode(hasher.finalize())
}

fn round_cochange6(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0
}

pub(crate) struct CochangePairs {
    pub(crate) file_commits: HashMap<String, usize>,
    pub(crate) pair_counts: BTreeMap<(String, String), usize>,
    pub(crate) scanned_commits: usize,
    pub(crate) skipped_large_commits: usize,
}

fn collect_commit_exposed_files(
    commit: &git::GitLogCommit,
    is_large: bool,
    rename_to_current: &mut HashMap<String, String>,
    exposure: &PathExposureFilter,
) -> Vec<String> {
    let mut exposed_files = BTreeSet::new();
    let mut commit_renames = Vec::new();
    for change in &commit.changes {
        let current = rename_to_current
            .get(&change.path)
            .cloned()
            .unwrap_or_else(|| change.path.clone());
        if let Some(old_path) = change
            .old_path
            .as_ref()
            .filter(|_| change.status.starts_with('R'))
        {
            commit_renames.push((old_path.clone(), current.clone()));
        }
        if !is_large && exposure.is_allowed(&current) {
            exposed_files.insert(current);
        }
    }
    rename_to_current.extend(commit_renames);
    exposed_files.into_iter().collect()
}

fn record_scoped_pairs(
    files: &[String],
    scope: &str,
    pair_counts: &mut BTreeMap<(String, String), usize>,
) {
    for (i, a) in files.iter().enumerate() {
        for b in &files[i + 1..] {
            if scope.is_empty() || path_in_scope(a, scope) || path_in_scope(b, scope) {
                *pair_counts.entry((a.clone(), b.clone())).or_insert(0) += 1;
            }
        }
    }
}

/// Shared bounded Git co-change pair accumulator used by both `analyze_cochange` and `verify` Diff X-Ray.
pub(crate) fn collect_cochange_pairs(
    snapshot: &git::GitLogSnapshot,
    exposure: &PathExposureFilter,
    scope: &str,
    budget: &BudgetCheck<'_>,
) -> Result<CochangePairs> {
    let mut rename_to_current: HashMap<String, String> = HashMap::new();
    let mut file_commits: HashMap<String, usize> = HashMap::new();
    let mut pair_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut scanned_commits = 0usize;
    let mut skipped_large_commits = 0usize;

    for commit in &snapshot.commits {
        budget()?;
        let is_large = commit.changes.len() > MAX_COCHANGE_FILES_PER_COMMIT;
        let files =
            collect_commit_exposed_files(commit, is_large, &mut rename_to_current, exposure);
        if is_large {
            skipped_large_commits += 1;
            continue;
        }
        scanned_commits += 1;
        for f in &files {
            *file_commits.entry(f.clone()).or_insert(0) += 1;
        }
        record_scoped_pairs(&files, scope, &mut pair_counts);
    }
    Ok(CochangePairs {
        file_commits,
        pair_counts,
        scanned_commits,
        skipped_large_commits,
    })
}

/// Return top-`max_items` untouched co-change siblings (`(changed_file, untouched_sibling, count)`)
/// for Diff X-Ray diagnostics on passing `verify` runs.
pub fn collect_untouched_cochange_siblings(
    conn: &dyn AnalyzeLattice,
    root: &Path,
    changed_paths: &[String],
    policy: Option<&WorkspacePathPolicy>,
    max_items: usize,
) -> Result<Vec<(String, String, usize)>> {
    if changed_paths.is_empty() || max_items == 0 {
        return Ok(Vec::new());
    }
    let adapter = config::load_adapter_index_only(root, None)?;
    let exposure = PathExposureFilter::new(root, &adapter, policy)?;
    let snapshot = git::collect_bounded_log_name_status(
        root,
        None,
        MAX_COCHANGE_COMMITS,
        MAX_COCHANGE_LOG_BYTES,
    )?;
    let mut siblings: Vec<(String, String, usize)> = Vec::new();
    conn.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        &mut |budget| {
            let pairs = collect_cochange_pairs(&snapshot, &exposure, "", budget)?;
            let changed_set: HashSet<&str> = changed_paths.iter().map(String::as_str).collect();
            for ((a, b), count) in pairs.pair_counts {
                if count < 2 {
                    continue;
                }
                let a_changed = changed_set.contains(a.as_str());
                let b_changed = changed_set.contains(b.as_str());
                if a_changed && !b_changed {
                    siblings.push((a, b, count));
                } else if b_changed && !a_changed {
                    siblings.push((b, a, count));
                }
            }
            for (changed, sib_path, shared) in conn.analyze_shared_callee_siblings(changed_paths)? {
                budget()?;
                if shared > 0
                    && !changed_set.contains(sib_path.as_str())
                    && exposure.is_allowed(&sib_path)
                {
                    siblings.push((changed, sib_path, shared));
                }
            }
            Ok(())
        },
    )?;
    siblings.sort_by(|x, y| y.2.cmp(&x.2).then_with(|| x.1.cmp(&y.1)));
    let mut seen_sibling = HashSet::new();
    siblings.retain(|(_, sib, _)| seen_sibling.insert(sib.clone()));
    siblings.truncate(max_items);
    Ok(siblings)
}

pub(super) fn analyze_cochange(
    conn: &dyn AnalyzeLattice,
    root: &Path,
    target: &str,
    base: Option<&str>,
    policy: Option<&WorkspacePathPolicy>,
    options: &QueryOptions,
    budget: &BudgetCheck<'_>,
) -> Result<CochangeAnalyzeView> {
    budget()?;
    ensure!(
        (1..=MAX_PAGE_SIZE).contains(&options.limit),
        "limit must be between 1 and {MAX_PAGE_SIZE}"
    );
    let scope = strip_selector_uri_prefix(target.trim())
        .trim_end_matches('/')
        .to_owned();
    let scope = if scope == "." { String::new() } else { scope };

    let adapter = config::load_adapter_index_only(root, None)?;
    let exposure = PathExposureFilter::new(root, &adapter, policy)?;
    let snapshot = git::collect_bounded_log_name_status(
        root,
        base,
        MAX_COCHANGE_COMMITS,
        MAX_COCHANGE_LOG_BYTES,
    )?;
    let graph_generation = conn
        .metadata_optional(MetadataKey::OutputRoot)?
        .context("output_root metadata missing")?;
    let fingerprint = cochange_fingerprint(
        &graph_generation,
        snapshot.head_oid.as_ref().map(|o| o.as_str()),
        base,
        snapshot.base_oid.as_ref().map(|o| o.as_str()),
        &scope,
        exposure.fingerprint(),
    );
    if let Some(previous) = options.generation.as_deref() {
        ensure!(
            previous.len() >= 8 && fingerprint.starts_with(previous),
            "Git cochange history or policy changed; restart at offset 0 without generation"
        );
    }
    if options.offset > 0 && options.generation.is_none() {
        bail!("continuation requires generation from the previous page");
    }

    let CochangePairs {
        file_commits,
        pair_counts,
        scanned_commits,
        skipped_large_commits,
    } = collect_cochange_pairs(&snapshot, &exposure, &scope, budget)?;

    let candidate_paths: BTreeSet<String> = pair_counts
        .keys()
        .flat_map(|(a, b)| [a.clone(), b.clone()])
        .collect();
    let static_linked = conn.analyze_static_file_pairs(&candidate_paths, budget)?;

    let mut unlinked: Vec<(String, String, usize, usize, usize, f64)> = pair_counts
        .into_iter()
        .filter(|(pair, _)| !static_linked.contains(pair))
        .map(|((a, b), count)| {
            let ca = file_commits.get(&a).copied().unwrap_or(count);
            let cb = file_commits.get(&b).copied().unwrap_or(count);
            let conf = round_cochange6(count as f64 / ca.min(cb).max(1) as f64);
            (a, b, count, ca, cb, conf)
        })
        .collect();
    unlinked.sort_by(|x, y| {
        y.2.cmp(&x.2)
            .then_with(|| y.5.total_cmp(&x.5))
            .then_with(|| (&x.0, &x.1).cmp(&(&y.0, &y.1)))
    });

    ensure!(
        git::git_head_oid(root)?.as_deref() == snapshot.head_oid.as_ref().map(|o| o.as_str()),
        "Git HEAD changed while computing cochange; restart at offset 0"
    );
    if let Some(rev) = base.map(str::trim).filter(|s| !s.is_empty()) {
        ensure!(
            Some(git::resolve_git_commit(root, rev)?).as_deref()
                == snapshot.base_oid.as_ref().map(|o| o.as_str()),
            "Git base ref changed while computing cochange; restart at offset 0"
        );
    }
    let total = unlinked.len();
    let items: Vec<CochangePairView> = page_slice(&unlinked, options)
        .iter()
        .map(|(a, b, count, ca, cb, conf)| CochangePairView {
            file_a: a.clone(),
            file_b: b.clone(),
            cochange_count: *count as u64,
            commits_a: *ca as u64,
            commits_b: *cb as u64,
            confidence: *conf,
            static_edge: false,
        })
        .collect();
    let pairs = paging::page_view(items, total, options, &fingerprint);

    Ok(CochangeAnalyzeView {
        mode: "cochange".to_owned(),
        target: scope,
        base: base.map(str::to_owned),
        summary: CochangeSummaryView {
            commits_scanned: scanned_commits as u64,
            commits_skipped_large: skipped_large_commits as u64,
            max_commits: MAX_COCHANGE_COMMITS as u64,
            max_files_per_commit: MAX_COCHANGE_FILES_PER_COMMIT as u64,
            unlinked_pairs: total as u64,
        },
        pairs,
        generation: fingerprint,
        graph_generation,
    })
}
