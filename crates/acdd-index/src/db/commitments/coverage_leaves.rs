use super::leaf_encoding::{encode_coverage_fields, key, new_leaf_hasher, LeafEncode};
use anyhow::{Context, Result};
use hashbrown::{HashMap, HashSet};
use rayon::prelude::*;
use rusqlite::{types::ValueRef, Connection};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};

fn cmp_coverage_prefix(
    left: (i64, i64, &str, &str, &str),
    right: (i64, i64, &str, &str, &str),
) -> std::cmp::Ordering {
    left.0
        .cmp(&right.0)
        .then_with(|| left.1.cmp(&right.1))
        .then_with(|| left.2.as_bytes().cmp(right.2.as_bytes()))
        .then_with(|| left.3.as_bytes().cmp(right.3.as_bytes()))
        .then_with(|| left.4.as_bytes().cmp(right.4.as_bytes()))
}

fn collect_dictionary_rows(
    mut rows: rusqlite::Rows<'_>,
    dictionary: &mut HashMap<i64, String>,
) -> Result<bool> {
    while let Some(row) = rows.next()? {
        let (ValueRef::Integer(id), ValueRef::Text(text)) = (row.get_ref(0)?, row.get_ref(1)?)
        else {
            return Ok(false);
        };
        let Ok(text) = std::str::from_utf8(text) else {
            return Ok(false);
        };
        dictionary.insert(id, text.to_owned());
    }
    Ok(true)
}

fn coverage_dictionary(
    conn: &Connection,
    sql: &str,
    encoded: Option<&str>,
) -> Result<Option<HashMap<i64, String>>> {
    let mut statement = conn.prepare_cached(sql)?;
    let rows = if let Some(encoded) = encoded {
        statement.query([encoded])?
    } else {
        statement.query([])?
    };
    let mut dictionary = HashMap::new();
    if !collect_dictionary_rows(rows, &mut dictionary)? {
        return Ok(None);
    }
    Ok(Some(dictionary))
}

fn owner_language_expression_dictionary(
    conn: &Connection,
    filter: &str,
    encoded: Option<&str>,
) -> Result<Option<HashMap<i64, String>>> {
    let mut statement = conn.prepare(&format!(
        "SELECT DISTINCT expression_id FROM coverage_owner_language {filter}"
    ))?;
    let mut rows = if let Some(encoded) = encoded {
        statement.query([encoded])?
    } else {
        statement.query([])?
    };
    let mut expression_ids = HashSet::new();
    while let Some(row) = rows.next()? {
        let ValueRef::Integer(id) = row.get_ref(0)? else {
            return Ok(None);
        };
        expression_ids.insert(id);
    }
    drop(rows);
    drop(statement);

    let mut expression_ids: Vec<_> = expression_ids.into_iter().collect();
    expression_ids.sort_unstable();
    let mut dictionary = HashMap::with_capacity(expression_ids.len());
    for ids in expression_ids.chunks(900) {
        let mut placeholders = String::with_capacity(ids.len() * 2);
        for index in 0..ids.len() {
            if index > 0 {
                placeholders.push(',');
            }
            placeholders.push('?');
        }
        let sql = format!(
            "SELECT expression_id,expression FROM coverage_expressions WHERE expression_id IN ({placeholders})"
        );
        let mut statement = conn.prepare_cached(&sql)?;
        let rows = statement.query(rusqlite::params_from_iter(ids.iter()))?;
        if !collect_dictionary_rows(rows, &mut dictionary)? {
            return Ok(None);
        }
    }
    Ok(Some(dictionary))
}

fn owner_filter(owners: Option<&BTreeSet<String>>) -> Result<(Option<String>, &'static str)> {
    let encoded = owners.map(serde_json::to_string).transpose()?;
    let filter = if owners.is_some() {
        "WHERE path_id IN(SELECT path_id FROM path_dictionary WHERE path IN(SELECT value FROM json_each(?1)))"
    } else {
        ""
    };
    Ok((encoded, filter))
}

fn collect_hashed_leaves<'a, R, F>(
    by_owner: HashMap<&'a str, Vec<R>>,
    parallel: bool,
    hash_owner: F,
) -> BTreeMap<String, String>
where
    R: Send,
    F: Fn((&'a str, Vec<R>)) -> (String, String) + Sync + Send,
{
    if parallel {
        by_owner.into_par_iter().map(hash_owner).collect()
    } else {
        by_owner.into_iter().map(hash_owner).collect()
    }
}

pub(super) fn canonical_coverage_leaves(
    conn: &Connection,
    owners: Option<&BTreeSet<String>>,
    paths: &HashMap<i64, String>,
) -> Result<Option<BTreeMap<String, String>>> {
    let (encoded, filter) = owner_filter(owners)?;
    let encoded = encoded.as_deref();
    let expression_sql = if owners.is_some() {
        format!("SELECT expression_id,expression FROM coverage_expressions WHERE expression_id IN(SELECT expression_id FROM resolution_coverage {filter})")
    } else {
        "SELECT expression_id,expression FROM coverage_expressions".to_owned()
    };
    let evidence_sql = if owners.is_some() {
        format!("SELECT evidence_id,evidence FROM coverage_evidence WHERE evidence_id IN(SELECT evidence_id FROM resolution_coverage {filter})")
    } else {
        "SELECT evidence_id,evidence FROM coverage_evidence".to_owned()
    };
    let Some(expressions) = coverage_dictionary(conn, &expression_sql, encoded)? else {
        return Ok(None);
    };
    let Some(evidence) = coverage_dictionary(conn, &evidence_sql, encoded)? else {
        return Ok(None);
    };
    let mut statuses = HashSet::new();
    {
        let mut statement = conn.prepare_cached(&format!(
            "SELECT DISTINCT status FROM resolution_coverage {filter}"
        ))?;
        let mut rows = if let Some(encoded) = encoded {
            statement.query([encoded])?
        } else {
            statement.query([])?
        };
        while let Some(row) = rows.next()? {
            let ValueRef::Text(status) = row.get_ref(0)? else {
                return Ok(None);
            };
            let Ok(status) = std::str::from_utf8(status) else {
                return Ok(None);
            };
            statuses.insert(status.to_owned());
        }
    }
    let mut statement = conn.prepare(&format!(
        "SELECT path_id,line,span,expression_id,status,evidence_id,reason_id,in_loop FROM resolution_coverage {filter}"
    ))?;
    let mut rows = if let Some(encoded) = encoded {
        statement.query([encoded])?
    } else {
        statement.query([])?
    };
    struct CoverageRow<'a> {
        line: i64,
        span: i64,
        expression: &'a str,
        status: &'a str,
        evidence: &'a str,
        reason: i64,
        in_loop: i64,
    }
    let mut by_owner: HashMap<&str, Vec<CoverageRow<'_>>> = HashMap::new();
    let mut accepted = 0;
    while let Some(row) = rows.next()? {
        let (
            ValueRef::Integer(path),
            ValueRef::Integer(line),
            ValueRef::Integer(span),
            ValueRef::Integer(expression),
            ValueRef::Text(status),
            ValueRef::Integer(proof),
            ValueRef::Integer(reason),
            ValueRef::Integer(in_loop),
        ) = (
            row.get_ref(0)?,
            row.get_ref(1)?,
            row.get_ref(2)?,
            row.get_ref(3)?,
            row.get_ref(4)?,
            row.get_ref(5)?,
            row.get_ref(6)?,
            row.get_ref(7)?,
        )
        else {
            return Ok(None);
        };
        let owner = paths
            .get(&path)
            .with_context(|| format!("resolution_coverage references missing owner path {path}"))?;
        let expression = expressions.get(&expression).with_context(|| {
            format!("resolution_coverage references missing expression {expression}")
        })?;
        let proof = evidence
            .get(&proof)
            .with_context(|| format!("resolution_coverage references missing evidence {proof}"))?;
        let Ok(status) = std::str::from_utf8(status) else {
            return Ok(None);
        };
        let Some(status) = statuses.get(status) else {
            return Ok(None);
        };
        by_owner
            .entry(owner.as_str())
            .or_default()
            .push(CoverageRow {
                line,
                span,
                expression: expression.as_str(),
                status: status.as_str(),
                evidence: proof.as_str(),
                reason,
                in_loop,
            });
        accepted += 1;
    }
    let hash_owner = |(owner, mut rows): (&str, Vec<CoverageRow<'_>>)| {
        rows.sort_unstable_by(|left, right| {
            cmp_coverage_prefix(
                (
                    left.line,
                    left.span,
                    left.expression,
                    left.status,
                    left.evidence,
                ),
                (
                    right.line,
                    right.span,
                    right.expression,
                    right.status,
                    right.evidence,
                ),
            )
            .then_with(|| left.reason.cmp(&right.reason))
        });
        let mut hasher = new_leaf_hasher("resolution_coverage", owner);
        for row in rows {
            hasher.update([0xff]);
            encode_coverage_fields(
                &mut hasher,
                owner,
                [row.line, row.span],
                [row.expression, row.status, row.evidence],
            );
            hasher.encode_int(row.reason);
            hasher.encode_int(row.in_loop);
        }
        (
            key("resolution_coverage", owner),
            hex::encode(hasher.finalize()),
        )
    };
    let leaves = collect_hashed_leaves(by_owner, accepted >= 8192, hash_owner);
    Ok(Some(leaves))
}

fn hash_owner_coverage_group<T>(
    table: &str,
    owner: &str,
    mut rows: Vec<T>,
    sort: impl FnMut(&T, &T) -> std::cmp::Ordering,
    encode_row: impl Fn(&mut sha2::Sha256, &str, &T),
) -> (String, String) {
    rows.sort_unstable_by(sort);
    let mut hasher = new_leaf_hasher(table, owner);
    for row in &rows {
        hasher.update([0xff]);
        encode_row(&mut hasher, owner, row);
    }
    (key(table, owner), hex::encode(hasher.finalize()))
}

pub(super) fn canonical_owner_language_leaves(
    conn: &Connection,
    owners: Option<&BTreeSet<String>>,
    paths: &HashMap<i64, String>,
) -> Result<Option<BTreeMap<String, String>>> {
    let (encoded, filter) = owner_filter(owners)?;
    let encoded = encoded.as_deref();
    let evidence_sql = format!(
        "SELECT evidence_id,evidence FROM coverage_evidence WHERE evidence_id IN(SELECT evidence_id FROM coverage_owner_language {filter})"
    );
    let Some(expressions) = owner_language_expression_dictionary(conn, filter, encoded)? else {
        return Ok(None);
    };
    let Some(evidence) = coverage_dictionary(conn, &evidence_sql, encoded)? else {
        return Ok(None);
    };
    let mut statement = conn.prepare(&format!(
        "SELECT path_id,line,span,expression_id,status,evidence_id,language FROM coverage_owner_language {filter}"
    ))?;
    let mut rows = if let Some(encoded) = encoded {
        statement.query([encoded])?
    } else {
        statement.query([])?
    };
    struct OwnerLanguageRow<'a> {
        line: i64,
        span: i64,
        expression: &'a str,
        status: String,
        evidence: &'a str,
        language: String,
    }
    let mut by_owner: HashMap<&str, Vec<OwnerLanguageRow<'_>>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let (
            ValueRef::Integer(path),
            ValueRef::Integer(line),
            ValueRef::Integer(span),
            ValueRef::Integer(expression),
            ValueRef::Text(status),
            ValueRef::Integer(proof),
            ValueRef::Text(language),
        ) = (
            row.get_ref(0)?,
            row.get_ref(1)?,
            row.get_ref(2)?,
            row.get_ref(3)?,
            row.get_ref(4)?,
            row.get_ref(5)?,
            row.get_ref(6)?,
        )
        else {
            return Ok(None);
        };
        let (Some(owner), Some(expression), Some(proof)) = (
            paths.get(&path),
            expressions.get(&expression),
            evidence.get(&proof),
        ) else {
            return Ok(None);
        };
        let (Ok(status), Ok(language)) =
            (std::str::from_utf8(status), std::str::from_utf8(language))
        else {
            return Ok(None);
        };
        by_owner
            .entry(owner.as_str())
            .or_default()
            .push(OwnerLanguageRow {
                line,
                span,
                expression: expression.as_str(),
                status: status.to_owned(),
                evidence: proof.as_str(),
                language: language.to_owned(),
            });
    }
    let leaves = collect_hashed_leaves(by_owner.into_iter().collect(), false, |(owner, rows)| {
        hash_owner_coverage_group(
            "coverage_owner_language",
            owner,
            rows,
            |left, right| {
                cmp_coverage_prefix(
                    (
                        left.line,
                        left.span,
                        left.expression,
                        &left.status,
                        left.evidence,
                    ),
                    (
                        right.line,
                        right.span,
                        right.expression,
                        &right.status,
                        right.evidence,
                    ),
                )
                .then_with(|| left.language.as_bytes().cmp(right.language.as_bytes()))
            },
            |hasher, owner, row| {
                encode_coverage_fields(
                    hasher,
                    owner,
                    [row.line, row.span],
                    [row.expression, &row.status, row.evidence],
                );
                hasher.encode_text(&row.language);
            },
        )
    });
    Ok(Some(leaves))
}

pub(super) fn canonical_language_count_leaves(
    conn: &Connection,
    owners: Option<&BTreeSet<String>>,
    paths: &HashMap<i64, String>,
) -> Result<Option<BTreeMap<String, String>>> {
    let (encoded, filter) = owner_filter(owners)?;
    let encoded = encoded.as_deref();
    let mut statement = conn.prepare(&format!(
        "SELECT path_id,language,status,records FROM coverage_language_counts {filter}"
    ))?;
    let mut rows = if let Some(encoded) = encoded {
        statement.query([encoded])?
    } else {
        statement.query([])?
    };
    struct CountRow {
        language: String,
        status: String,
        records: i64,
    }
    let mut by_owner: HashMap<&str, Vec<CountRow>> = HashMap::new();
    while let Some(row) = rows.next()? {
        let (
            ValueRef::Integer(path),
            ValueRef::Text(language),
            ValueRef::Text(status),
            ValueRef::Integer(records),
        ) = (
            row.get_ref(0)?,
            row.get_ref(1)?,
            row.get_ref(2)?,
            row.get_ref(3)?,
        )
        else {
            return Ok(None);
        };
        let Some(owner) = paths.get(&path) else {
            return Ok(None);
        };
        let (Ok(language), Ok(status)) =
            (std::str::from_utf8(language), std::str::from_utf8(status))
        else {
            return Ok(None);
        };
        by_owner.entry(owner.as_str()).or_default().push(CountRow {
            language: language.to_owned(),
            status: status.to_owned(),
            records,
        });
    }
    let hash_owner = |(owner, mut rows): (&str, Vec<CountRow>)| {
        rows.sort_unstable_by(|left, right| {
            left.language
                .as_bytes()
                .cmp(right.language.as_bytes())
                .then_with(|| left.status.as_bytes().cmp(right.status.as_bytes()))
                .then_with(|| left.records.cmp(&right.records))
        });
        let mut hasher = new_leaf_hasher("coverage_language_counts", owner);
        for row in rows {
            hasher.update([0xff]);
            hasher.encode_text(owner);
            hasher.encode_text(&row.language);
            hasher.encode_text(&row.status);
            hasher.encode_int(row.records);
        }
        (
            key("coverage_language_counts", owner),
            hex::encode(hasher.finalize()),
        )
    };
    let leaves = collect_hashed_leaves(by_owner.into_iter().collect(), false, |(o, r)| {
        hash_owner((o, r))
    });
    Ok(Some(leaves))
}
