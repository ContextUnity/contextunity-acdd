//! Collection selection and spec-path ownership matching.

use crate::spec::{parse_spec_with_collections, SpecDocument};
use acdd_core::config::SpecConfig;
use acdd_core::errors::AcddError;
use std::collections::BTreeMap;

/// Return configured spec collections or the default `milestones` + `plans` map.
pub fn effective_spec_collections(
    specs: &BTreeMap<String, SpecConfig>,
) -> BTreeMap<String, SpecConfig> {
    if specs.is_empty() {
        acdd_core::config::default_specs()
    } else {
        specs.clone()
    }
}

/// Return all configured collections matching `selector` either by literal collection key
/// or by `effective_builtin_base(Some(key)) == Some(selector)`.
pub fn matching_spec_collections<'a>(
    collections: &'a BTreeMap<String, SpecConfig>,
    selector: &str,
) -> Vec<(&'a String, &'a SpecConfig)> {
    if selector.is_empty() {
        return Vec::new();
    }
    collections
        .iter()
        .filter(|(k, cfg)| {
            k.as_str() == selector || cfg.effective_builtin_base(Some(k.as_str())) == Some(selector)
        })
        .collect()
}

/// Match a workspace-relative spec path to its owning collection key by longest matching pattern.
pub fn match_spec_collection(
    collections: &BTreeMap<String, SpecConfig>,
    spec_relpath: &str,
) -> Option<String> {
    let norm = spec_relpath.trim().replace('\\', "/");
    let norm = norm.strip_prefix("./").unwrap_or(&norm);
    collections
        .iter()
        .filter_map(|(name, cfg)| {
            cfg.longest_matching_pattern_len(norm)
                .map(|len| (name, len))
        })
        .max_by_key(|(_, len)| *len)
        .map(|(name, _)| name.clone())
}

/// Parse `raw` spec content using its owning collection resolved from `rel_path`.
pub fn parse_spec_at_relpath(
    raw: &str,
    rel_path: &str,
    collections: &BTreeMap<String, SpecConfig>,
) -> Result<(Option<String>, SpecDocument), AcddError> {
    let col = match_spec_collection(collections, rel_path);
    let owning = col
        .as_deref()
        .and_then(|key| collections.get_key_value(key).map(|(k, v)| (k.as_str(), v)));
    let doc = parse_spec_with_collections(raw, owning, collections)?;
    Ok((col, doc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_spec_collection_uses_longest_matching_pattern_only() {
        let mut collections = BTreeMap::new();
        collections.insert(
            "broad".to_owned(),
            SpecConfig {
                paths: vec![
                    "docs".to_owned(),
                    "very/long/unrelated/collection/pattern/that/does/not/match".to_owned(),
                ],
                ..SpecConfig::default()
            },
        );
        collections.insert(
            "narrow".to_owned(),
            SpecConfig {
                path: Some("docs/milestones".to_owned()),
                ..SpecConfig::default()
            },
        );

        assert_eq!(
            match_spec_collection(&collections, "docs/milestones/AC-001.md").as_deref(),
            Some("narrow"),
            "an unrelated long pattern on 'broad' must not beat 'narrow's longer matching pattern"
        );
    }
}
