//! Declaring file and line of repository rules and zones: the single pure position owner for
//! `.acdd/lint/*.yaml` files and `acdd-rule` blocks. Positions come from a safe structure scan of the
//! YAML text whose layout and lexing follow the YAML the parsed value was deserialised from.

mod node;
mod scanner;

use node::NodeKind;
use scanner::Scanner;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Declaring file and 1-based line of a rule or zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RuleSource {
    pub path: String,
    pub line: usize,
}

impl RuleSource {
    /// Location-free origin of rules and zones whose file and line are not recorded.
    pub(crate) const LINT_CONFIG: &'static str = "lint configuration";

    /// `path:line` of the recorded declaration.
    pub fn location(&self) -> String {
        format!("{}:{}", self.path, self.line)
    }
}

/// Parsed root shape of rule YAML: a `rules:` mapping (`.acdd/lint`), a root sequence, or one rule mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleLayout {
    RulesSection,
    RootSequence,
    SingleRule,
}

/// Document line of each of `count` parsed rule entries of `yaml`, whose first line is document line
/// `base_line`, for the parsed root `layout`: each entry's own start line. A single rule reports
/// `base_line`; an entry without its own event reports the `rules:` key line, else `base_line`.
pub(crate) fn rule_entry_lines(
    yaml: &str,
    base_line: usize,
    count: usize,
    layout: RuleLayout,
) -> Vec<usize> {
    let root = (layout != RuleLayout::SingleRule)
        .then(|| Scanner::parse(yaml))
        .flatten();
    let (exact, enclosing) = match (layout, &root) {
        (RuleLayout::RootSequence, Some(root)) => (root.item_lines(), 0),
        (RuleLayout::RulesSection, Some(root)) => {
            root.entry("rules").map_or((Vec::new(), 0), |(key, rules)| {
                (rules.item_lines(), key.line)
            })
        }
        _ => (Vec::new(), 0),
    };
    exact
        .into_iter()
        .chain(std::iter::repeat(enclosing))
        .map(|line| base_line + line)
        .take(count)
        .collect()
}

/// Document line of each of `names` declared as a key of the top-level `zones:` mapping of `yaml` (the
/// first declaration wins); a zone without its own key event reports the `zones:` key line, else `base_line`.
pub(crate) fn zone_key_lines<'a>(
    yaml: &str,
    base_line: usize,
    names: impl IntoIterator<Item = &'a String>,
) -> BTreeMap<String, usize> {
    let root = Scanner::parse(yaml);
    let zones = root.as_ref().and_then(|root| root.entry("zones"));
    let mut exact = BTreeMap::new();
    for (key, _) in zones.map_or(&[][..], |(_, zones)| zones.pairs()) {
        if let NodeKind::Scalar(name) = &key.kind {
            exact.entry(name.as_str()).or_insert(key.line);
        }
    }
    let enclosing = zones.map_or(0, |(key, _)| key.line);
    names
        .into_iter()
        .map(|name| {
            let line = exact.get(name.as_str()).copied().unwrap_or(enclosing);
            (name.clone(), base_line + line)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_entry_lines_cover_layouts_and_structural_hazards() {
        let cases: &[(&str, &str, &[usize])] = &[
            ("compact", "rules:\n- id: a\n  paths:\n  - x\n- id: b\n", &[2, 5]),
            ("indented", "rules:\n  - id: a\n    edge_kinds:\n    - calls\n  - id: b\n", &[2, 5]),
            ("dash_alone", "rules:\n  -\n    id: a\n  -\n    id: b\n", &[3, 5]),
            ("compact_dash_alone", "rules:\n-\n  id: a\n-\n  id: b\n", &[3, 5]),
            ("quoted_multiline_scalars", "rules:\n- id: a\n  message: \"x\n- id: fake\n  y\"\n- id: b\n  fix: 'it''s\n- id: fake'\n- id: c\n", &[2, 6, 9]),
            ("plain_quote_and_dash", "rules:\n- id: a\n  message: Example, \"unfinished\n- id: b\n  message: Example - 'unfinished\n- id: c\n", &[2, 4, 6]),
            ("separator_comments_blanks", "---\n# c\n\nrules:\n\n  # c\n  - id: a\n\n  - id: b\r\n", &[7, 9]),
            ("crlf", "rules:\r\n- id: a\r\n- id: b\r\n", &[2, 3]),
            (
                "block_scalar_bodies",
                "rules:\n- id: a\n  message: |\n    - id: fake\n    rules:\n- id: b\n  fix: >-\n    - id: fake\n- id: c\n",
                &[2, 6, 9],
            ),
            ("utf8", "rules:\n- id: \"ключ\"\n  message: \"日本語\"\n- id: b\n", &[2, 4]),
            ("quoted_double", "\"rules\" : # c\n- id: a\n- id: b\n", &[2, 3]),
            ("quoted_single", "'rules':\n  - id: a\n  - id: b\n", &[2, 3]),
            ("unicode_escaped_key", "zones: {}\n\"\\u0072ules\":\n- id: a\n", &[3]),
            (
                "document_markers",
                "--- # YAML document header\nrules:\n- id: a\n- id: b\n... # end\n",
                &[3, 4],
            ),
            ("flow_inline", "\"rules\": [{id: a}, {id: b}]\n", &[1, 1]),
            ("flow_multiline", "zones: {}\nrules: [\n  {id: a},\n  {id: b},\n]\n", &[3, 4]),
            ("flow_next_line", "# c\nrules:\n  [\n  {id: a},\n  {id: b}\n  ]\n", &[4, 5]),
            ("flow_root", "{\nrules: [{id: a}],\nzones: {z: [x]}\n}\n", &[2]),
            ("anchor_and_alias", "rules: &r\n  [&a {id: a},\n  *a]\n", &[2, 3]),
            ("entry_without_event", "# c\nrules:\n- id: a\n", &[3, 2]),
            ("no_rules_key", "# c\nzones: {}\n", &[1]),
            ("shadowed_scalar_anchor", "x: &r rules\ny: &r {a: 1}\n*r :\n- id: a\n", &[1]),
        ];
        for &(name, yaml, want) in cases {
            assert_eq!(
                rule_entry_lines(yaml, 1, want.len(), RuleLayout::RulesSection),
                want,
                "{name}"
            );
        }
    }

    #[test]
    fn rule_entry_lines_follow_the_parsed_root_shape() {
        use RuleLayout::{RootSequence, SingleRule};
        let cases: &[(&str, RuleLayout, usize, &[usize])] = &[
            ("- id: a\n- id: b\n", RootSequence, 11, &[11, 12]),
            ("  - id: a\n  - id: b\n", RootSequence, 1, &[1, 2]),
            ("-\n  id: a\n-\n  id: b\n", RootSequence, 1, &[2, 4]),
            (
                "--- # h\n- id: a\n- id: b\n... # end\n",
                RootSequence,
                4,
                &[5, 6],
            ),
            (
                "- message: |2\n    - id: fake\n- id: b\n",
                RootSequence,
                1,
                &[1, 3],
            ),
            (
                "[{id: a, message: \"x\n- id: fake\n  y\"}, {id: b}]\n",
                RootSequence,
                4,
                &[4, 6],
            ),
            (
                "[{id: a, message: 'x\n- id: fake'}, {id: b}]\n",
                RootSequence,
                4,
                &[4, 5],
            ),
            (
                "[{id: a, message: plain\n- continuation}, {id: b}]\n",
                RootSequence,
                4,
                &[4, 5],
            ),
            ("[\n  {id: a},\n  {id: b}\n]\n", RootSequence, 4, &[5, 6]),
            ("kind: x\nrules:\n  - unexpected\n", SingleRule, 4, &[4]),
            ("\n\nid: a\nkind: x\n", SingleRule, 4, &[4]),
        ];
        for &(yaml, layout, base, want) in cases {
            assert_eq!(
                rule_entry_lines(yaml, base, want.len(), layout),
                want,
                "{yaml}"
            );
        }
    }

    #[test]
    fn zone_key_lines_skip_comments_globs_and_block_scalars() {
        let yaml = "rules: []\nzones:\n  # c\n  core:\n  - a\n  \"quoted\":\n    - b\n  'single': [x]\n  note: |\n    plain:\n  last:\n    - c\n  \"api:edge\":\n    - d\n  'it''s: x':\n    - e\n  \"say \\\"hi\\\"\": [f]\n  \"esc\\u003Aaped\": [g]\nsettings: {}\n";
        let names: Vec<String> = [
            "core",
            "last",
            "note",
            "quoted",
            "single",
            "api:edge",
            "it's: x",
            "say \"hi\"",
            "esc:aped",
        ]
        .map(str::to_owned)
        .to_vec();
        let zones = zone_key_lines(yaml, 1, &names);
        let got: Vec<_> = names.iter().map(|n| zones[n]).collect();
        assert_eq!(got, [4, 11, 9, 6, 8, 13, 15, 17, 18]);
        let after_plain = "rules:\n- id: a\n  message: Example, \"unfinished\n- id: b\n  message: Example - 'x\nzones:\n  a: [x]\n";
        for (yaml, want) in [("---  # h\nzones:\n  a: [x]\n", 3), (after_plain, 7)] {
            assert_eq!(
                zone_key_lines(yaml, 1, &["a".to_owned()])["a"],
                want,
                "{yaml}"
            );
        }
    }

    #[test]
    fn flow_zones_report_their_own_key_line() {
        let names = ["flow_zone".to_owned()];
        for (yaml, want) in [
            ("rules: []\nzones: { flow_zone: [a] }\n", 2),
            ("\"zones\": { flow_zone: [a] }\n", 1),
            ("zones:\n  { flow_zone: [a] }\n", 2),
            ("{zones: {flow_zone: [a]}}\n", 1),
            ("# c\nzones:\n  {\n  flow_zone: [a]\n  }\n", 4),
            ("{\nzones: {flow_zone: [a]}\n}\n", 2),
            ("zones: {\n  flow_zone: [a],\n}\n", 2),
            (
                "zones: {\"api:edge\": [a],\n  \"flow\\u005Fzone\": [b]}\n",
                2,
            ),
            ("# c\nzones: {other: [a]}\n", 2),
            ("rules: []\n", 1),
        ] {
            assert_eq!(zone_key_lines(yaml, 1, &names)["flow_zone"], want, "{yaml}");
        }
    }
}
