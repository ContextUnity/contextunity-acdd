//! Joining the targets of alternative branches.

use super::super::types::{same_target, TypeTarget};

fn join_tuple_elements<'a>(
    targets: &[TypeTarget<'a>],
    linker: Option<&dyn crate::languages::profile::LanguageLinker>,
) -> Option<TypeTarget<'a>> {
    let TypeTarget::Tuple(first) = targets.first()? else {
        return None;
    };
    let arity = first.len();
    if !targets
        .iter()
        .all(|t| matches!(t, TypeTarget::Tuple(items) if items.len() == arity))
    {
        return None;
    }
    let joined = (0..arity)
        .map(|i| {
            join_branch_targets(
                targets
                    .iter()
                    .filter_map(|t| match t {
                        TypeTarget::Tuple(items) => Some(items[i].clone()),
                        _ => None,
                    })
                    .collect(),
                true,
                linker,
            )
        })
        .collect();
    Some(TypeTarget::Tuple(joined))
}

pub(super) fn join_branch_targets<'a>(
    targets: Vec<TypeTarget<'a>>,
    collapse_identical_local: bool,
    linker: Option<&dyn crate::languages::profile::LanguageLinker>,
) -> TypeTarget<'a> {
    if targets.is_empty() || targets.iter().all(|t| matches!(t, TypeTarget::Unknown)) {
        return TypeTarget::Unknown;
    }
    if targets.len() == 1 {
        return targets.into_iter().next().unwrap();
    }
    if let Some(special) = linker.and_then(|linker| {
        linker.join_language_targets(&targets, &|targets| {
            join_branch_targets(targets, true, Some(linker))
        })
    }) {
        return special;
    }
    if let Some(tuple) = join_tuple_elements(&targets, linker) {
        return tuple;
    }
    let first = &targets[0];
    let allow_collapse = !matches!(
        first,
        TypeTarget::Unknown | TypeTarget::Ambiguous | TypeTarget::Candidates { .. }
    ) && (collapse_identical_local || !matches!(first, TypeTarget::Local(_)));
    if allow_collapse && targets[1..].iter().all(|other| same_target(first, other)) {
        return targets.into_iter().next().unwrap();
    }
    TypeTarget::join(targets)
}
