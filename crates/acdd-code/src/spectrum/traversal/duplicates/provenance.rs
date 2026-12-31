use crate::languages::LanguageProfile;
use crate::models::tags::CoverageStatus;
use crate::store::lattice::LatticeView;
use acdd_core::contracts::facts::UnresolvedReason;
use anyhow::Result;
use std::collections::HashSet;

/// The path below a standard-library root, using the profile's path syntax.
fn strip_std_root<'a>(profile: &dyn LanguageProfile, path: &'a str) -> Option<&'a str> {
    let (root, rest) = profile.type_syntax().split_first(path)?;
    profile.is_stdlib(root).then_some(rest)
}

/// The external import module named by an external-import coverage `subject`, as a profile path.
fn external_import_target(profile: &dyn LanguageProfile, subject: &str) -> Option<String> {
    let syntax = profile.type_syntax();
    let normalized = syntax.from_dotted(subject.trim());
    let trimmed = syntax.without_generics(&normalized);
    (!trimmed.is_empty()).then(|| trimmed.into_owned())
}

fn has_positive_standard_trait_provenance(
    profile: &dyn LanguageProfile,
    base_trait: &str,
    reason: UnresolvedReason,
    subject: &str,
    method: &str,
) -> bool {
    let syntax = profile.type_syntax();
    if syntax.relative(base_trait).is_some() {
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
        if let Some((_, tail)) = syntax.split_first(base_trait) {
            let combined = format!("{import_target}{}{tail}", syntax.separator);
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
pub(super) fn load_shadowed_paths(lattice: &dyn LatticeView) -> Result<HashSet<i64>> {
    let shadows_std_root = |name: &str, language: &str| {
        crate::languages::by_id(language).is_some_and(|profile| {
            external_import_target(profile, name)
                .is_some_and(|path| profile.is_stdlib(profile.type_syntax().last(&path)))
        })
    };
    let mut paths = HashSet::new();
    for (path_id, name, language) in lattice.shadowed_stdlib_paths()? {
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
    lattice: &dyn LatticeView,
    shadowed_paths: &HashSet<i64>,
) -> Result<HashSet<String>> {
    let external_status = CoverageStatus::External.as_str();
    let mut approved = HashSet::new();
    for c in lattice.standard_mapper_candidates()? {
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
        ) = (
            c.id,
            c.owner_path_id,
            c.impl_trait_segments,
            c.coverage_status,
            c.expression,
            c.evidence,
            c.reason,
            c.language,
            c.name,
        );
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
            || profile.type_syntax().without_generics(&expression) != base_trait.as_str()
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
