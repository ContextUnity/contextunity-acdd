//! Declarative tool-name matcher table (built-in rows extended by `hooks.matchers`).

use acdd_core::config::hooks::{ToolMatcherConfig, ToolMatcherKind as Kind};

const BUILTIN: &[(&str, Kind)] = &[
    ("read", Kind::Read),
    ("read_file", Kind::Read),
    ("ctx_read", Kind::ReadWrapper),
    ("grep", Kind::Search),
    ("glob", Kind::Search),
    ("grep_search", Kind::Search),
    ("search_file_content", Kind::Search),
    ("ctx_tree", Kind::Tree),
    ("list_directory", Kind::Tree),
    ("bash", Kind::Shell),
    ("run_command", Kind::Shell),
    ("shell", Kind::Shell),
    ("run_shell_command", Kind::Shell),
    ("ctx_shell", Kind::ShellWrapper),
    ("edit", Kind::Write),
    ("edit_file", Kind::Write),
    ("multiedit", Kind::Write),
    ("write", Kind::Write),
    ("write_file", Kind::Write),
    ("replace", Kind::Write),
    ("apply_patch", Kind::Write),
];

/// Behavior class of `tool`, ignoring case; MCP-namespaced names (`mcp__<server>__<tool>`,
/// Gemini `mcp_<server>_<tool>`) match their longest `_`-delimited row suffix; custom rows win.
pub(super) fn classify(tool: &str, custom: &[ToolMatcherConfig]) -> Option<Kind> {
    let name = tool.to_ascii_lowercase();
    let custom_rows = custom
        .iter()
        .map(|r| (r.tool.to_ascii_lowercase(), r.kind, true));
    let builtin_rows = BUILTIN
        .iter()
        .map(|&(row, kind)| (row.to_owned(), kind, false));
    custom_rows
        .chain(builtin_rows)
        .filter(|(row, ..)| {
            name == *row || (name.starts_with("mcp_") && name.ends_with(&format!("_{row}")))
        })
        .max_by_key(|(row, _, is_custom)| (*is_custom, row.len()))
        .map(|(_, kind, _)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::config::hooks::HooksConfig;

    #[test]
    fn classify_builtin_prefixed_and_custom_rows() {
        let hooks: HooksConfig = serde_json::from_str(
            r#"{"mode":"advisory","matchers":[{"tool":"MyRead","kind":"read"},{"tool":"bash","kind":"shell_wrapper"}]}"#,
        )
        .unwrap();
        assert!(hooks.enabled && hooks.scope_guard);
        for (tool, expected) in [
            ("Grep", Some(Kind::Search)),
            ("mcp__lean-ctx__ctx_read", Some(Kind::ReadWrapper)),
            ("mcp_lean-ctx_ctx_read", Some(Kind::ReadWrapper)),
            ("ctx_shell", Some(Kind::ShellWrapper)),
            ("mcp__x__myread", Some(Kind::Read)),
            ("Bash", Some(Kind::ShellWrapper)),
            ("apply_patch", Some(Kind::Write)),
            ("run_command", Some(Kind::Shell)),
            ("edit_file", Some(Kind::Write)),
            ("spread", None),
            ("custom_grep", None),
            ("Unknown", None),
        ] {
            assert_eq!(classify(tool, &hooks.matchers), expected, "{tool}");
        }
        assert!(serde_json::from_str::<HooksConfig>(r#"{"unknown":1}"#).is_err());
    }
}
