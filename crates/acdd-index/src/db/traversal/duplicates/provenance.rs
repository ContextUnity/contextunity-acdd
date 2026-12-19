use crate::languages::LanguageProfile;
use crate::models::{
    details::NodeDetailKey,
    tags::{CoverageStatus, EdgeKind, NodeKind},
};
use acdd_core::contracts::facts::UnresolvedReason;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;

fn strip_trait_generics(raw: &str) -> Option<&str> {
    let base = raw
        .trim()
        .split('<')
        .next()
        .unwrap_or(raw)
        .trim()
        .trim_start_matches("::");
    (!base.is_empty()).then_some(base)
}

/// The path below a standard-library root, using the profile's path separator.
fn strip_std_root<'a>(profile: &dyn LanguageProfile, path: &'a str) -> Option<&'a str> {
    let (root, rest) = path.split_once(profile.type_syntax().separator)?;
    profile.is_stdlib(root).then_some(rest)
}

/// The external import module named by an external-import coverage `subject`, as a profile path.
fn external_import_target(profile: &dyn LanguageProfile, subject: &str) -> Option<String> {
    let separator = profile.type_syntax().separator;
    let normalized = subject.trim().replace('.', separator);
    let trimmed = normalized.trim_start_matches(separator);
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn has_positive_standard_trait_provenance(
    profile: &dyn LanguageProfile,
    base_trait: &str,
    reason: UnresolvedReason,
    subject: &str,
    method: &str,
) -> bool {
    let separator = profile.type_syntax().separator;
    if ["self", "super", "crate"].iter().any(|root| {
        base_trait
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with(separator))
    }) {
        return false;
    }
    let import_target = (reason == UnresolvedReason::ExternalImportCall)
        .then(|| external_import_target(profile, subject))
        .flatten();
    if let Some(import_target) = import_target {
        if !profile.is_stdlib(&import_target) {
            return false;
        }
        let standard = |path: &str| profile.is_standard_mapper_path(path, method);
        if let Some(std_rel) = strip_std_root(profile, base_trait) {
            return standard(std_rel);
        }
        if let Some((_, tail)) = base_trait.split_once(separator) {
            let combined = format!("{import_target}{separator}{tail}");
            return strip_std_root(profile, &combined).is_some_and(standard);
        }
        return strip_std_root(profile, &import_target).is_some_and(standard);
    }
    profile.is_prelude_mapper_trait(base_trait, method)
        && reason == UnresolvedReason::LanguageBuiltin
}

/// Paths whose standard-library provenance is unprovable: macro gaps, module-level macro calls, glob
/// imports, and local modules, imports, or import symbols whose last segment is a standard-library
/// root of the owning profile.
pub(super) fn load_shadowed_paths(conn: &Connection) -> Result<HashSet<i64>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT DISTINCT rc.path_id, NULL, NULL
         FROM resolution_coverage rc
         JOIN coverage_expressions ce ON ce.expression_id = rc.expression_id
         WHERE ce.expression = '{macro_gap}'
         UNION
         SELECT DISTINCT e.path_id, NULL, NULL
         FROM edges e
         JOIN nodes s ON s.node_hash = e.src_hash
         JOIN nodes d ON d.node_hash = e.dst_hash
         WHERE e.kind = '{calls}'
           AND s.kind IN ('{module}', '{module_decl}')
           AND d.kind = '{macro_kind}'
         UNION
         SELECT DISTINCT d.owner_id, NULL, NULL
         FROM dependencies d
         WHERE d.kind = '{imports}'
           AND (d.symbol = '*' OR d.symbol LIKE '%::*' OR d.symbol LIKE '%.*')
         UNION
         SELECT n.path_id, n.name, o.language
         FROM nodes n
         JOIN nodes o ON o.path_id = n.path_id AND o.kind = '{impl_kind}'
         WHERE n.kind IN ('{module}', '{module_decl}', 'import')
         UNION
         SELECT d.owner_id, d.symbol, o.language
         FROM dependencies d
         JOIN nodes o ON o.path_id = d.owner_id AND o.kind = '{impl_kind}'
         WHERE d.kind = '{imports}'",
        macro_gap = acdd_core::contracts::facts::MACRO_EXPANSION_NOT_ANALYZED_MARKER,
        calls = EdgeKind::Calls.as_str(),
        module = NodeKind::Module.as_str(),
        module_decl = NodeKind::ModuleDeclaration.as_str(),
        macro_kind = NodeKind::Macro.as_str(),
        imports = EdgeKind::Imports.as_str(),
        impl_kind = NodeKind::Impl.as_str(),
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    let shadows_std_root = |name: &str, language: &str| {
        crate::languages::by_id(language).is_some_and(|profile| {
            external_import_target(profile, name).is_some_and(|path| {
                path.rsplit(profile.type_syntax().separator)
                    .next()
                    .is_some_and(|root| profile.is_stdlib(root))
            })
        })
    };
    let mut paths = HashSet::new();
    for row in rows {
        let (path_id, name, language) = row?;
        if name
            .zip(language)
            .is_none_or(|(name, language)| shadows_std_root(&name, &language))
        {
            paths.insert(path_id);
        }
    }
    Ok(paths)
}

pub(super) fn load_standard_mapper_method_ids(
    conn: &Connection,
    shadowed_paths: &HashSet<i64>,
) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT m.id,
                owner.path_id,
                json_extract(owner.details, '$.{impl_trait}.expr.segments'),
                COALESCE(rc.status, ''),
                COALESCE(ce.expression, ''),
                COALESCE(ev.evidence, ''),
                COALESCE(rc.reason_id, 0),
                owner.language,
                m.name
         FROM nodes m
         JOIN edges e_own ON e_own.dst_hash = m.node_hash AND e_own.kind = '{contains}'
         JOIN nodes owner ON owner.node_hash = e_own.src_hash AND owner.kind = '{impl_kind}'
         LEFT JOIN resolution_coverage rc
           ON rc.path_id = owner.path_id
          AND rc.line = owner.line
         LEFT JOIN coverage_expressions ce ON ce.expression_id = rc.expression_id
         LEFT JOIN coverage_evidence ev ON ev.evidence_id = rc.evidence_id
         WHERE m.kind = '{method}'
           AND json_extract(owner.details, '$.{impl_trait}.text') IS NOT NULL
           AND NOT EXISTS (
               SELECT 1
               FROM edges e_impl
               WHERE e_impl.kind = '{implements}'
                 AND (e_impl.src_hash = m.node_hash OR e_impl.src_hash = owner.node_hash)
           )",
        impl_trait = NodeDetailKey::IMPL_TRAIT,
        contains = EdgeKind::Contains.as_str(),
        impl_kind = NodeKind::Impl.as_str(),
        method = NodeKind::Method.as_str(),
        implements = EdgeKind::Implements.as_str(),
    ))?;
    let external_status = CoverageStatus::External.as_str();
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            UnresolvedReason::from_id(row.get::<_, i64>(6)?),
            row.get::<_, String>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;
    let mut approved = HashSet::new();
    for entry in rows {
        let (
            method_id,
            owner_path,
            segments,
            status,
            expression,
            subject,
            reason,
            language,
            method,
        ) = entry?;
        let Some(profile) = crate::languages::by_id(&language) else {
            continue;
        };
        let Some(Ok(segments)) = segments.as_deref().map(serde_json::from_str::<Vec<String>>)
        else {
            continue;
        };
        let base_trait = &segments.join(profile.type_syntax().separator);
        if shadowed_paths.contains(&owner_path)
            || status != external_status
            || strip_trait_generics(&expression) != Some(base_trait)
        {
            continue;
        }
        if has_positive_standard_trait_provenance(profile, base_trait, reason, &subject, &method) {
            approved.insert(method_id);
        }
    }
    Ok(approved)
}

pub(super) fn is_trivial_trait_mapper(is_standard_mapper_impl: bool, stmt_len: usize) -> bool {
    is_standard_mapper_impl && stmt_len <= 6
}
