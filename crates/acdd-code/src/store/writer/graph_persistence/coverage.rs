//! Coverage rows: canonical preparation, language attribution, and SQL persistence.
use super::super::batch::{BorrowedSqlValue, MultiValueBatch};
use super::super::dictionary::PathDictionaryCache;
use crate::models::compact_graph::{CompactCoverage, CompactGraph};
use crate::models::{tags::CoverageStatus, FileEntry};
use crate::semantic::typed_facts::TypedFacts;
use anyhow::{Context, Result};
use rayon::prelude::*;
use rusqlite::Connection;
use std::collections::BTreeMap;

fn compare_coverage_rows(left: &CompactCoverage, right: &CompactCoverage) -> std::cmp::Ordering {
    left.path
        .as_bytes()
        .cmp(right.path.as_bytes())
        .then_with(|| left.line.cmp(&right.line))
        .then_with(|| left.span.cmp(&right.span))
        .then_with(|| left.expression.as_bytes().cmp(right.expression.as_bytes()))
        .then_with(|| left.status.cmp(&right.status))
        .then_with(|| left.evidence.as_bytes().cmp(right.evidence.as_bytes()))
}

/// Drops bare rows an occurrence's other rows make phantom: a bare `unresolved` row beside a
/// `resolved` one, and a bare `resolved` row beside one naming its evidence. A row with evidence
/// (a rule's diagnostic, a reason subject) always stays, as does a same-line row at another span.
fn without_phantom_rows<'a>(sorted: &[&'a CompactCoverage]) -> Vec<&'a CompactCoverage> {
    let mut kept = Vec::with_capacity(sorted.len());
    for occurrence in sorted.chunk_by(|left, right| {
        (&left.path, left.line, left.span, &left.expression)
            == (&right.path, right.line, right.span, &right.expression)
    }) {
        let resolved =
            |row: &&CompactCoverage| row.status.as_str() == CoverageStatus::Resolved.as_str();
        let any_resolved = occurrence.iter().any(resolved);
        let labelled = occurrence
            .iter()
            .any(|row| resolved(row) && !row.evidence.is_empty());
        kept.extend(occurrence.iter().copied().filter(|row| {
            let unresolved = row.status.as_str() == CoverageStatus::Unresolved.as_str();
            !row.evidence.is_empty()
                || !((any_resolved && unresolved) || (labelled && resolved(row)))
        }));
    }
    kept
}

type HtmlCoverageOwners<'a> =
    hashbrown::HashMap<&'a str, hashbrown::HashMap<(usize, &'a str), Option<&'a str>>>;

/// Canonical borrowed coverage input shared by SQL persistence and sealing.
pub(in crate::store::writer) struct PreparedCoverage<'a> {
    pub(in crate::store::writer) rows: Vec<&'a CompactCoverage>,
    file_languages: hashbrown::HashMap<&'a str, &'a str>,
    html_owners: HtmlCoverageOwners<'a>,
    html_islands: hashbrown::HashMap<&'a str, Vec<(usize, usize)>>,
}

type FileHtmlCoverageOwners<'a> = (
    hashbrown::HashMap<(usize, &'a str), Option<&'a str>>,
    Vec<(usize, usize)>,
);

fn inline_script_language_of(file_facts: &TypedFacts) -> Option<(&'static str, &'static str)> {
    file_facts
        .nodes
        .iter()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module)
        .and_then(|node| {
            let host = node.language.as_str();
            let script = crate::languages::by_id(host)?.inline_script_language()?;
            Some((host, script))
        })
}

fn extract_html_coverage_owners<'a>(
    file_facts: &'a TypedFacts,
    host_language: &'static str,
    script_language: &'static str,
) -> FileHtmlCoverageOwners<'a> {
    let node_languages: hashbrown::HashMap<_, _> = file_facts
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.language.as_str()))
        .collect();
    let islands: Vec<_> = file_facts
        .nodes
        .iter()
        .filter(|node| {
            node.kind == crate::models::tags::NodeKind::IslandScope
                && node.language.as_str() == script_language
        })
        .map(|node| (node.line, node.end_line))
        .collect();
    let mut owners = hashbrown::HashMap::new();
    for reference in &file_facts.references {
        let Some(language) = node_languages.get(reference.source.as_str()).copied() else {
            continue;
        };
        let entry = owners
            .entry((reference.line, reference.expression.as_str()))
            .or_insert(Some(language));
        if *entry != Some(language) {
            *entry = None;
        }
    }
    owners.retain(|(line, _), language| {
        let whole_line_script = islands
            .iter()
            .any(|(first, last)| first <= line && line <= last);
        match language {
            Some(lang) if *lang == script_language => !whole_line_script,
            Some(lang) if *lang == host_language => whole_line_script,
            None => whole_line_script,
            _ => false,
        }
    });
    (owners, islands)
}

impl<'a> PreparedCoverage<'a> {
    pub(in crate::store::writer) fn new(
        graph: &'a CompactGraph,
        facts: &'a BTreeMap<String, TypedFacts>,
        entries: Option<&'a [FileEntry]>,
    ) -> Self {
        let mut rows: Vec<_> = graph.coverage.iter().collect();
        if !rows
            .windows(2)
            .all(|pair| compare_coverage_rows(pair[0], pair[1]).is_le())
        {
            if rows.len() >= 8192 {
                rows.par_sort_unstable_by(|left, right| compare_coverage_rows(left, right));
            } else {
                rows.sort_unstable_by(|left, right| compare_coverage_rows(left, right));
            }
        }
        rows.dedup_by(|later, first| compare_coverage_rows(first, later).is_eq());
        let mut prepared = Self {
            rows: without_phantom_rows(&rows),
            file_languages: entries
                .into_iter()
                .flatten()
                .filter(|entry| !entry.language.is_empty())
                .map(|entry| (entry.path.as_str(), entry.language.as_str()))
                .collect(),
            html_owners: hashbrown::HashMap::new(),
            html_islands: hashbrown::HashMap::new(),
        };
        for (path, file_facts) in facts {
            if let Some(module) = file_facts
                .nodes
                .iter()
                .find(|node| node.kind == crate::models::tags::NodeKind::Module)
            {
                prepared
                    .file_languages
                    .insert(path.as_str(), module.language.as_str());
            }
            let Some((host_language, script_language)) = inline_script_language_of(file_facts)
            else {
                continue;
            };
            let (owners, islands) =
                extract_html_coverage_owners(file_facts, host_language, script_language);
            if !owners.is_empty() {
                prepared.html_owners.insert(path.as_str(), owners);
            }
            if !islands.is_empty() {
                prepared.html_islands.insert(path.as_str(), islands);
            }
        }
        prepared
    }

    pub(in crate::store::writer) fn file_language(&self, path: &str) -> Option<&'a str> {
        self.file_languages.get(path).copied()
    }

    pub(in crate::store::writer) fn owner_language(
        &self,
        row: &CompactCoverage,
    ) -> Option<&'a str> {
        let host = self.file_language(row.path.as_ref());
        self.html_owners
            .get(row.path.as_ref())
            .and_then(|owners| owners.get(&(row.line, row.expression.as_str())))
            .map(|language| language.or(host).unwrap_or(""))
    }

    pub(in crate::store::writer) fn language<'b>(
        &'b self,
        row: &CompactCoverage,
        fallback: Option<&'b str>,
    ) -> Option<&'b str> {
        if let Some(language) = self.owner_language(row) {
            return (!language.is_empty()).then_some(language);
        }
        let base = self
            .file_language(row.path.as_ref())
            .or_else(|| fallback.filter(|lang| !lang.is_empty()));
        if let Some(islands) = self.html_islands.get(row.path.as_ref()) {
            let script = base.and_then(|lang| {
                crate::languages::by_id(lang)
                    .and_then(crate::languages::LanguageProfile::inline_script_language)
            });
            if islands
                .iter()
                .any(|(first, last)| *first <= row.line && row.line <= *last)
            {
                script.or(base)
            } else {
                base
            }
        } else {
            base
        }
    }
}

fn flush_owner_language_counts<'a>(
    path_id: i64,
    pending: &mut Vec<(&'a str, &'a str, i64)>,
    language_counts: &mut hashbrown::HashMap<(i64, &'a str, &'a str), i64>,
) {
    for (language, status, count) in pending.drain(..) {
        *language_counts
            .entry((path_id, language, status))
            .or_default() += count;
    }
}

type CoverageOwnerLanguages<'a> = (
    hashbrown::HashMap<&'a str, i64>,
    hashbrown::HashMap<i64, String>,
);

fn preload_coverage_owner_languages<'a>(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    coverage: &PreparedCoverage<'a>,
    capacity: usize,
) -> Result<CoverageOwnerLanguages<'a>> {
    let mut owned_languages: hashbrown::HashMap<i64, String> = hashbrown::HashMap::new();
    let mut path_ids: hashbrown::HashMap<&'a str, i64> =
        hashbrown::HashMap::with_capacity(capacity);
    let mut missing_owners = Vec::new();
    let mut previous_path = None;
    for c in &coverage.rows {
        if previous_path != Some(c.path.as_ref()) {
            let owner_id = path_cache.get_or_insert(tx, &c.path)?;
            path_ids.insert(c.path.as_ref(), owner_id);
            previous_path = Some(c.path.as_ref());
            if coverage.file_language(c.path.as_ref()).is_none() {
                missing_owners.push(owner_id);
            }
        }
    }
    if !missing_owners.is_empty() {
        let encoded = serde_json::to_string(&missing_owners)?;
        let mut statement = tx.prepare_cached(
            "SELECT p.path_id, f.language FROM files f JOIN path_dictionary p ON p.path=f.path WHERE p.path_id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = statement.query([encoded.as_str()])?;
        while let Some(row) = rows.next()? {
            let owner_id: i64 = row.get(0)?;
            let language: String = row.get(1)?;
            if !language.is_empty() {
                owned_languages.insert(owner_id, language);
            }
        }
    }
    Ok((path_ids, owned_languages))
}

fn increment_owner_language_count<'a>(
    counts: &mut Vec<(&'a str, &'a str, i64)>,
    language: &'a str,
    status: &'a str,
) {
    if let Some((_, _, count)) = counts
        .iter_mut()
        .find(|(lang, st, _)| *lang == language && *st == status)
    {
        *count += 1;
    } else {
        counts.push((language, status, 1));
    }
}

/// Persists prepared coverage rows, their HTML owner languages, and per-language counts.
pub(super) fn persist_coverage(
    tx: &Connection,
    path_cache: &mut PathDictionaryCache,
    coverage: &PreparedCoverage<'_>,
    capacity: usize,
    evidence_ids: &hashbrown::HashMap<&str, i64>,
    expression_ids: &hashbrown::HashMap<&str, i64>,
) -> Result<()> {
    let coverage_rows = &coverage.rows;
    let (path_ids, owned_languages) =
        preload_coverage_owner_languages(tx, path_cache, coverage, capacity)?;
    let mut language_counts: hashbrown::HashMap<(i64, &str, &str), i64> =
        hashbrown::HashMap::with_capacity(capacity.saturating_mul(2));
    let mut coverage_tuples = Vec::with_capacity(coverage_rows.len());
    let mut owner_language_tuples = Vec::new();
    let mut current_path = None;
    let mut current_owner_id = None;
    let mut owner_language_counts = Vec::new();
    for c in coverage_rows {
        let owner_id = if current_path == Some(c.path.as_ref()) {
            current_owner_id.context("coverage path ID cache is missing the current path")?
        } else {
            if let Some(previous_owner_id) = current_owner_id {
                flush_owner_language_counts(
                    previous_owner_id,
                    &mut owner_language_counts,
                    &mut language_counts,
                );
            }
            let owner_id = *path_ids
                .get(c.path.as_ref())
                .context("missing preloaded coverage path ID")?;
            current_path = Some(c.path.as_ref());
            current_owner_id = Some(owner_id);
            owner_id
        };
        let line = i64::try_from(c.line)?;
        let span = i64::try_from(c.span)?;
        let expression_id = *expression_ids
            .get(c.expression.as_str())
            .context("missing coverage expression")?;
        let evidence_id = *evidence_ids
            .get(c.evidence.as_ref())
            .context("missing coverage evidence")?;
        coverage_tuples.push((
            owner_id,
            line,
            span,
            expression_id,
            c.status.as_str(),
            evidence_id,
            c.reason.id(),
            i64::from(c.in_loop),
        ));
        if let Some(language) = coverage.owner_language(c) {
            owner_language_tuples.push((
                owner_id,
                line,
                span,
                expression_id,
                c.status.as_str(),
                evidence_id,
                language,
            ));
        }
        if let Some(item_language) =
            coverage.language(c, owned_languages.get(&owner_id).map(String::as_str))
        {
            increment_owner_language_count(
                &mut owner_language_counts,
                item_language,
                c.status.as_str(),
            );
        }
    }
    if let Some(owner_id) = current_owner_id {
        flush_owner_language_counts(owner_id, &mut owner_language_counts, &mut language_counts);
    }
    coverage_tuples.sort_unstable();
    let mut coverage_batch = MultiValueBatch::<8, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT OR IGNORE INTO resolution_coverage(path_id,line,span,expression_id,status,evidence_id,reason_id,in_loop) VALUES",
    )?;
    for row in coverage_tuples {
        coverage_batch.push([
            BorrowedSqlValue::Integer(row.0),
            BorrowedSqlValue::Integer(row.1),
            BorrowedSqlValue::Integer(row.2),
            BorrowedSqlValue::Integer(row.3),
            BorrowedSqlValue::Text(row.4),
            BorrowedSqlValue::Integer(row.5),
            BorrowedSqlValue::Integer(row.6),
            BorrowedSqlValue::Integer(row.7),
        ])?;
    }
    coverage_batch.flush()?;
    if !owner_language_tuples.is_empty() {
        owner_language_tuples.sort_unstable();
        let mut owner_language_batch = MultiValueBatch::<7, BorrowedSqlValue<'_>>::new(
            tx,
            "INSERT OR IGNORE INTO coverage_owner_language(path_id,line,span,expression_id,status,evidence_id,language) VALUES",
        )?;
        for row in owner_language_tuples {
            owner_language_batch.push([
                BorrowedSqlValue::Integer(row.0),
                BorrowedSqlValue::Integer(row.1),
                BorrowedSqlValue::Integer(row.2),
                BorrowedSqlValue::Integer(row.3),
                BorrowedSqlValue::Text(row.4),
                BorrowedSqlValue::Integer(row.5),
                BorrowedSqlValue::Text(row.6),
            ])?;
        }
        owner_language_batch.flush()?;
    }
    let mut language_count_batch = MultiValueBatch::<4, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT INTO coverage_language_counts(path_id,language,status,records) VALUES",
    )?;
    let mut sorted_counts: Vec<_> = language_counts.into_iter().collect();
    sorted_counts.sort_unstable_by_key(|(key, _)| *key);
    for ((path_id, language, status), count) in sorted_counts {
        language_count_batch.push([
            BorrowedSqlValue::Integer(path_id),
            BorrowedSqlValue::Text(language),
            BorrowedSqlValue::Text(status),
            BorrowedSqlValue::Integer(count),
        ])?;
    }
    language_count_batch.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bare_rows_of_the_same_occurrence_are_phantom() {
        let row = |span, status: &str, evidence: &str| CompactCoverage {
            path: "a.py".into(),
            line: 1,
            span,
            expression: "foo".into(),
            status: status.into(),
            reason: Default::default(),
            evidence: evidence.into(),
            in_loop: false,
        };
        let rows = [
            row(0, "resolved", ""),
            row(0, "resolved", "rule"),
            row(0, "unresolved", ""),
            row(0, "unresolved", "rule"),
            row(9, "unresolved", ""),
        ];
        let kept: Vec<_> = without_phantom_rows(&rows.iter().collect::<Vec<_>>())
            .into_iter()
            .map(|row| (row.span, row.status.as_str(), row.evidence.as_ref()))
            .collect();
        assert_eq!(
            kept,
            [
                (0, "resolved", "rule"),
                (0, "unresolved", "rule"),
                (9, "unresolved", ""),
            ]
        );
    }
}
