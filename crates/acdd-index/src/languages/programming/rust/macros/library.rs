//! Known library `macro_rules!` macros classified from `declarative_macros.toml`.

#[derive(Debug, Clone, serde::Deserialize)]
struct DeclarativeMacroEntry {
    name: String,
    provider: String,
    pack: String,
    #[serde(default)]
    aliases: Vec<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct DeclarativeMacrosFile {
    macros: Vec<DeclarativeMacroEntry>,
}

static DECLARATIVE_MACRO_TABLE: std::sync::OnceLock<
    std::collections::HashMap<String, (&'static str, &'static str)>,
> = std::sync::OnceLock::new();

/// Classifies a known library macro (`declarative_macros.toml`) by provider and framework pack.
pub(crate) fn declarative_macro_classification(
    expression: &str,
) -> Option<(&'static str, &'static str)> {
    let table = DECLARATIVE_MACRO_TABLE.get_or_init(|| {
        let parsed: DeclarativeMacrosFile =
            ::toml::from_str(include_str!("../declarative_macros.toml"))
                .expect("declarative_macros.toml must be valid TOML");
        let mut map = std::collections::HashMap::new();
        for entry in parsed.macros {
            let provider: &'static str = Box::leak(entry.provider.into_boxed_str());
            let pack: &'static str = Box::leak(entry.pack.into_boxed_str());
            map.insert(entry.name.clone(), (provider, pack));
            if provider != "Rust standard library" {
                map.insert(format!("{provider}::{}", entry.name), (provider, pack));
            }
            for alias in entry.aliases {
                map.insert(alias, (provider, pack));
            }
        }
        map
    });
    let name = expression.strip_prefix("::").unwrap_or(expression);
    table.get(name).copied()
}
