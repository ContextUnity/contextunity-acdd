use super::super::parser::{Ecosystem, ManifestParser, ParsedManifest};

/// Parser for `go.mod` manifests.
pub(crate) struct GoParser;

/// Shared `go.mod` manifest parser instance.
pub(crate) static GO_PARSER: GoParser = GoParser;

impl ManifestParser for GoParser {
    fn filenames(&self) -> &'static [&'static str] {
        #[cfg(feature = "lang-go")]
        {
            &["go.mod", "go.sum"]
        }
        #[cfg(not(feature = "lang-go"))]
        {
            &["go.mod"]
        }
    }

    fn parse(&self, filename: &str, content: &str) -> ParsedManifest {
        let mut parsed = ParsedManifest::new(Ecosystem::Go);
        #[cfg(not(feature = "lang-go"))]
        let _ = filename;
        #[cfg(feature = "lang-go")]
        if filename == "go.sum" {
            parsed.extend_dependencies(content.lines().filter_map(first_module_token));
            return parsed.finish();
        }
        let mut in_require_block = false;
        for raw in content.lines() {
            let line = raw
                .split_once("//")
                .map_or(raw, |(before, _)| before)
                .trim();
            let dependency = if line.is_empty() {
                None
            } else if in_require_block {
                in_require_block = !line.starts_with(')');
                in_require_block.then_some(line)
            } else if let Some(rest) = line
                .strip_prefix("module")
                .filter(|rest| rest.starts_with(char::is_whitespace))
            {
                if let Some(module_path) = first_module_token(rest).filter(|module_path| {
                    !parsed
                        .module_prefixes
                        .iter()
                        .any(|existing| existing.prefix == *module_path)
                }) {
                    parsed.declare_root_namespace(module_path);
                }
                None
            } else if let Some(rest) = line
                .strip_prefix("require")
                .filter(|rest| rest.starts_with(|ch: char| ch.is_whitespace() || ch == '('))
            {
                let rest = rest.trim();
                match rest.strip_prefix('(') {
                    Some(after_paren) => after_paren
                        .split_once(')')
                        .map(|(inline, _)| inline)
                        .or_else(|| {
                            in_require_block = true;
                            Some(after_paren)
                        }),
                    None => Some(rest),
                }
            } else {
                None
            };
            if let Some(module) = dependency.and_then(first_module_token) {
                parsed.push_dependency(module);
            }
        }
        parsed.finish()
    }
}

fn first_module_token(line: &str) -> Option<String> {
    let token = line.split_whitespace().next()?;
    let token = token.trim_matches(['"', '`']);
    (!token.is_empty()).then(|| token.to_owned())
}
