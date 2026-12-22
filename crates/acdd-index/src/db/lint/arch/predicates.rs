//! Pure edge and external-symbol rule predicates shared by full-graph evaluation and the live edit pulse.

use super::membership::RuleSelectors;
use crate::db::lint::catalog::membership::SelectorPaths;
use crate::db::lint::catalog::rules::selector_has_internal_criteria;
use crate::db::lint::types::{ExternalOccurrence, IndexedNode};
use acdd_lint::ArchRuleSpec;

pub(in crate::db::lint) fn external_source_matches_selector<'a>(
    from: &SelectorPaths<'_>,
    path: &str,
    lang: Option<&str>,
    line: Option<usize>,
    nodes: impl IntoIterator<Item = &'a IndexedNode>,
) -> bool {
    if !from.matches_file(path, lang) {
        return false;
    }
    if !from.selector.has_node_scope() {
        return true;
    }
    let line_num = line.unwrap_or(1);
    nodes.into_iter().any(|n| {
        (line.is_none() || (line_num >= n.line && line_num <= n.end_line))
            && from.matches_node(n, lang)
    })
}

pub(in crate::db::lint) fn check_dependency_edge_violation(
    sels: &RuleSelectors<'_>,
    allow_only: bool,
    src: &IndexedNode,
    src_lang: Option<&str>,
    dst: &IndexedNode,
    dst_lang: Option<&str>,
) -> Option<String> {
    let (Some(from), Some(to)) = (&sels.from, &sels.to) else {
        return None;
    };
    if !from.matches_node(src, src_lang) {
        return None;
    }
    let in_to = selector_has_internal_criteria(to.selector) && to.matches_node(dst, dst_lang);
    let violated = if allow_only {
        let same_file = src.path == dst.path;
        let in_from = from.matches_node(dst, dst_lang);
        !same_file && !in_from && !in_to
    } else {
        in_to
    };
    violated.then(|| {
        if allow_only {
            format!(
                "disallowed dependency '{}' -> '{}' (target '{}' outside allow_only_dependencies whitelist)",
                src.qualname, dst.qualname, dst.path
            )
        } else {
            format!(
                "forbidden dependency '{}' -> '{}' ({} -> {})",
                src.qualname, dst.qualname, src.path, dst.path
            )
        }
    })
}

pub(in crate::db::lint) fn check_single_owner_edge_violation(
    sels: &RuleSelectors<'_>,
    src: &IndexedNode,
    src_lang: Option<&str>,
    dst: &IndexedNode,
    dst_lang: Option<&str>,
) -> Option<String> {
    let to = sels.to.as_ref()?;
    if sels.owners.admits(&src.path) {
        return None;
    }
    if let Some(from) = &sels.from {
        if !from.matches_node(src, src_lang) {
            return None;
        }
    }
    to.matches_node(dst, dst_lang).then(|| {
        format!(
            "single_owner violation: '{}' accesses '{}' outside owner_paths",
            src.path, dst.qualname
        )
    })
}

pub(in crate::db::lint) fn check_external_rule_violation(
    spec: &ArchRuleSpec,
    sels: &RuleSelectors<'_>,
    allow_only: bool,
    single_owner: bool,
    ext: &ExternalOccurrence,
) -> Option<(String, String)> {
    let to_sel = spec.to.as_ref()?;
    if allow_only {
        if let Some(prefix) =
            (spec.forbid_external_symbols.iter()).find(|pre| ext.matches_prefix(pre))
        {
            let display = ext.display_symbol().to_owned();
            let msg = format!("forbidden external dependency '{display}' matching '{prefix}'");
            return Some((msg, display));
        }
    }
    if to_sel.external_symbols.is_empty() {
        return None;
    }
    if single_owner && sels.owners.admits(&ext.path) {
        return None;
    }
    let matched = to_sel
        .external_symbols
        .iter()
        .find(|pre| ext.matches_prefix(pre));
    let violated = if allow_only {
        matched.is_none()
    } else {
        matched.is_some()
    };
    violated.then(|| {
        let display = ext.display_symbol().to_owned();
        let msg = if single_owner {
            format!(
                "single_owner violation: '{}' accesses external '{}' outside owner_paths",
                ext.path, display
            )
        } else if let Some(prefix) = matched {
            format!("forbidden external dependency '{display}' matching '{prefix}'")
        } else {
            format!(
                "disallowed external dependency '{display}' outside allow_only_dependencies whitelist"
            )
        };
        (msg, display)
    })
}
