//! Pure PreToolUse decision: intent extraction, fact plan, and verdict with concrete, encoded ACDD commands.

use super::guard::{GuardPolicyKind, GuardedVerdict, RuleClass};
use super::protocol::{HookDecision, ToolCall};
use super::shell::{self, quote, ShellAction};
use acdd_core::config::hooks::{HookMode, ToolMatcherKind as Kind};
use acdd_core::ports::code_client::HookPathSummary;
use std::collections::{BTreeMap, BTreeSet};

/// Batched hook probe facts returned by `CodeRequest::HookProbe`.
#[derive(Debug, Default)]
pub(super) struct HookFacts {
    pub(super) paths: BTreeMap<String, HookPathSummary>,
    pub(super) symbols: BTreeSet<(String, String)>,
}

/// Whole-file native reads longer than this many lines are redirected to ACDD.
const READ_LINES_THRESHOLD: u32 = 150;
/// Native reads limited to at most this many lines are edit-prep reads and always allowed.
const NARROW_READ_LIMIT: u64 = 80;
const CLIP_CHARS: usize = 80;

/// Phrasing surface of suggested ACDD commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Surface {
    Mcp,
    Cli,
}

/// What an intercepted call tries to do, with workspace-relative targets (`""` is the root).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Intent {
    Search {
        path: String,
        pattern: Option<String>,
    },
    Read {
        path: String,
        limit: Option<u64>,
        /// Read through a third-party wrapper: no native size or limit exemption.
        wrapper: bool,
    },
    Tree {
        path: String,
    },
    DirectAcdd {
        command: String,
        tool: String,
    },
}

/// Intents of a non-write call; `resolve` maps a raw target to its admitted workspace-relative path (targets it
/// rejects are skipped). Empty when nothing is interceptable or a required field (read path, search pattern) is
/// absent.
pub(super) fn intents(
    call: &ToolCall,
    kind: Kind,
    resolve: &dyn Fn(&str) -> Option<String>,
) -> Vec<Intent> {
    let one = |target: Option<&str>, make: &dyn Fn(String) -> Intent| {
        target.and_then(resolve).map(make).into_iter().collect()
    };
    let path_or_cwd = call.path.as_deref().or(Some("."));
    match kind {
        Kind::Read | Kind::ReadWrapper => one(call.path.as_deref(), &|path| Intent::Read {
            path,
            limit: call.limit,
            wrapper: kind == Kind::ReadWrapper,
        }),
        Kind::Search => one(call.pattern.as_ref().and(path_or_cwd), &|path| {
            Intent::Search {
                path,
                pattern: call.pattern.clone(),
            }
        }),
        Kind::Tree => one(path_or_cwd, &|path| Intent::Tree { path }),
        Kind::Shell | Kind::ShellWrapper => {
            let command = call.command.as_deref().unwrap_or("");
            let mut out = Vec::new();
            for target in shell::targets(command, kind == Kind::ShellWrapper) {
                if let ShellAction::Acdd(command) = target.action {
                    out.push(Intent::DirectAcdd {
                        command,
                        tool: call.tool.clone(),
                    });
                    continue;
                }
                for path in target.paths.iter().filter_map(|raw| resolve(raw)) {
                    out.push(match target.action {
                        ShellAction::Search => Intent::Search {
                            path,
                            pattern: target.pattern.clone(),
                        },
                        ShellAction::Tree => Intent::Tree { path },
                        _ => Intent::Read {
                            path,
                            limit: None,
                            wrapper: false,
                        },
                    });
                }
            }
            out
        }
        Kind::Write => Vec::new(),
    }
}

/// Distinct paths and `(search path, pattern)` exact-symbol lookups the index must answer for `intents`.
pub(super) fn plan(intents: &[Intent]) -> (Vec<String>, Vec<(String, String)>) {
    let (mut paths, mut searches) = (BTreeSet::new(), BTreeSet::new());
    for intent in intents {
        match intent {
            Intent::Search { path, pattern } => {
                paths.insert(path.clone());
                searches.extend(pattern.iter().map(|p| (path.clone(), p.clone())));
            }
            Intent::Read { path, .. } | Intent::Tree { path } => {
                paths.insert(path.clone());
            }
            Intent::DirectAcdd { .. } => {}
        }
    }
    (paths.into_iter().collect(), searches.into_iter().collect())
}

fn verdict(mode: HookMode, message: String) -> HookDecision {
    match mode {
        HookMode::Block => HookDecision::Block(message),
        HookMode::Advisory => HookDecision::Advisory(message),
    }
}

/// `text` as one command argument: shell-quoted for the CLI, a JSON string for MCP calls.
fn arg(surface: Surface, text: &str) -> String {
    match surface {
        Surface::Mcp => serde_json::Value::from(text).to_string(),
        Surface::Cli => quote(text),
    }
}

/// `[--path=<p>]` (attached, so a leading-dash path stays a value) / `path=<p>` scoping suffix; empty for the
/// workspace root.
fn scope(surface: Surface, path: &str) -> String {
    match (surface, path.is_empty()) {
        (_, true) => String::new(),
        (Surface::Mcp, false) => format!(", path={}", arg(surface, path)),
        (Surface::Cli, false) => format!(" --path={}", arg(surface, path)),
    }
}

/// ACDD alternative to reading the indexed `fact`'s file; native reads keep the size and `limit` exemptions.
fn read_hint(
    surface: Surface,
    path: &str,
    fact: HookPathSummary,
    limit: Option<u64>,
    wrapper: bool,
) -> Option<String> {
    let native_exempt =
        fact.lines <= READ_LINES_THRESHOLD || limit.is_some_and(|l| l <= NARROW_READ_LIMIT);
    if !wrapper && native_exempt {
        return None;
    }
    let size = match fact.lines {
        0 => String::new(),
        n => format!(" ({n} lines)"),
    };
    let target = arg(surface, path);
    Some(match (fact.is_doc, surface) {
        (true, Surface::Mcp) => format!("Use `get_doc(path_or_id={target}, detail=\"compact\")` for this indexed document."),
        (true, Surface::Cli) => format!("Run `{}` for this indexed document.", cli("docs get", " --detail compact", path)),
        (false, Surface::Mcp) => format!("Use `acdd_read(path={target}, mode=\"outline\")`{size}, then `selector=` for one symbol."),
        (false, Surface::Cli) => format!("Run `{}`{size}, then `--selector <Sym>` for one symbol.", cli("read", " --mode outline", path)),
    })
}

/// CLI `acdd <command>` with `options` before its quoted positional `value`, ending options with `--` when
/// `value` would parse as a flag.
fn cli(command: &str, options: &str, value: &str) -> String {
    let end = if value.starts_with('-') { " --" } else { "" };
    format!("acdd {command}{options}{end} {}", quote(value))
}

fn suggestion(intent: &Intent, facts: &HookFacts, surface: Surface) -> Option<String> {
    let indexed = |path: &str| {
        facts
            .paths
            .get(path)
            .copied()
            .filter(|f| f.is_file || f.is_dir)
    };
    let mcp = surface == Surface::Mcp;
    match intent {
        Intent::DirectAcdd { command, tool } => Some(format!(
            "Run `{command}` directly in Bash instead of through `{tool}`, which hides its structured output."
        )),
        Intent::Search { path, pattern } => {
            indexed(path)?;
            let query: String = pattern.as_deref().unwrap_or(path).chars().take(CLIP_CHARS).collect();
            if query.is_empty() {
                return None;
            }
            let hit = |p: &&String| facts.symbols.contains(&(path.clone(), (*p).clone()));
            Some(match pattern.as_ref().filter(hit) {
                Some(symbol) if mcp => format!("Use `code_map_inspect(selector={}{})` for the indexed symbol `{symbol}`.", arg(surface, symbol), scope(surface, path)),
                Some(symbol) => format!("Run `{}` for the indexed symbol `{symbol}`.", cli("query inspect", &scope(surface, path), symbol)),
                None if mcp => format!("Use `acdd_search(query={}{})` instead of raw text search on indexed code.", arg(surface, &query), scope(surface, path)),
                None => format!("Run `{}` instead of raw text search on indexed code.", cli("search", &scope(surface, path), &query)),
            })
        }
        Intent::Read { path, limit, wrapper } => {
            let fact = indexed(path).filter(|f| f.is_file)?;
            read_hint(surface, path, fact, *limit, *wrapper)
        }
        Intent::Tree { path } => {
            indexed(path)?;
            let (overview, find) = if mcp {
                ("`code_map_overview()`", format!("`acdd_search(query=<name>{})`", scope(surface, path)))
            } else {
                ("`acdd query overview`", format!("`acdd search{} <name>`", scope(surface, path)))
            };
            let then = if path.is_empty() { String::new() } else { format!(", then {find}") };
            Some(format!("Run {overview}{then} instead of listing indexed directories."))
        }
    }
}

/// Typed rule identifier for one intercepted `Intent`.
pub(super) fn rule_id(intent: &Intent) -> &'static str {
    match intent {
        Intent::Search { .. } => "code.raw_search",
        Intent::Read { .. } => "code.raw_read",
        Intent::Tree { .. } => "code.raw_tree",
        Intent::DirectAcdd { .. } => "code.direct_acdd",
    }
}

/// Verdict for the intercepted read/search/shell `intents` against the batched index `facts`, wrapped as a
/// [`GuardedVerdict`] ready for the shared `DebounceGuard` layer.
pub(super) fn decide_guarded(
    intents: &[Intent],
    facts: &HookFacts,
    surface: Surface,
    mode: HookMode,
    scope_key: &str,
) -> Option<GuardedVerdict> {
    intents.iter().find_map(|intent| {
        let message = suggestion(intent, facts, surface)?;
        Some(GuardedVerdict {
            rule_id: rule_id(intent),
            rule_class: RuleClass::Guidance,
            scope_key: scope_key.to_owned(),
            policy: GuardPolicyKind::Debounce,
            decision: verdict(mode, message),
        })
    })
}

/// Verdict for the intercepted read/search/shell `intents` against the batched index `facts`: the first one
/// ACDD can serve better.
#[cfg(test)]
pub(super) fn decide(
    intents: &[Intent],
    facts: &HookFacts,
    surface: Surface,
    mode: HookMode,
) -> HookDecision {
    decide_guarded(intents, facts, surface, mode, "").map_or(HookDecision::Allow, |v| v.decision)
}

/// Verdict for a write of `path` under the active claim `node`; `shield` carries in-scope pre-edit lines.
pub(super) fn decide_write(
    path: &str,
    node: &str,
    writable: bool,
    shield: Option<String>,
    surface: Surface,
    mode: HookMode,
) -> HookDecision {
    if writable {
        return shield.map_or(HookDecision::Allow, |lines| {
            HookDecision::Advisory(format!("pre_edit_shield for `{path}`: {lines}"))
        });
    }
    let target = arg(surface, path);
    verdict(
        mode,
        match surface {
            Surface::Mcp => format!("`{path}` is outside the scope of claim `{node}` or protected. Call `acdd_state(action=\"extend_scope\")` for node `{node}` with path {target} and a reason."),
            Surface::Cli => format!("`{path}` is outside the scope of claim `{node}` or protected. Run `acdd extend-scope {node} --path={target} --reason \"<why>\"`."),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(path: &str, fact: HookPathSummary, symbol: Option<&str>) -> HookFacts {
        HookFacts {
            paths: [(path.to_owned(), fact)].into(),
            symbols: symbol
                .map(|s| (path.to_owned(), s.to_owned()))
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn decision_matrix() {
        let file = |lines, is_doc| HookPathSummary {
            is_file: true,
            is_doc,
            lines,
            is_dir: false,
        };
        let dir = HookPathSummary {
            is_dir: true,
            ..HookPathSummary::default()
        };
        let search = |path: &str, pattern: &str| Intent::Search {
            path: path.into(),
            pattern: Some(pattern.into()),
        };
        let read = |path: &str, limit, wrapper| Intent::Read {
            path: path.into(),
            limit,
            wrapper,
        };
        let tree = |path: &str| Intent::Tree { path: path.into() };
        let block = |text: &str| HookDecision::Block(text.into());
        let rows = [
            (search("src", "fn main"), facts("src", dir, None), Surface::Cli, block("Run `acdd search --path=src 'fn main'` instead of raw text search on indexed code.")),
            (search("", "it's"), facts("", dir, None), Surface::Cli, block("Run `acdd search 'it'\\''s'` instead of raw text search on indexed code.")),
            (search("my dir", "ü"), facts("my dir", dir, None), Surface::Mcp, block("Use `acdd_search(query=\"ü\", path=\"my dir\")` instead of raw text search on indexed code.")),
            (search("src", "Foo"), facts("src", dir, Some("Foo")), Surface::Mcp, block("Use `code_map_inspect(selector=\"Foo\", path=\"src\")` for the indexed symbol `Foo`.")),
            (search("src", "-x"), facts("src", dir, Some("-x")), Surface::Cli, block("Run `acdd query inspect --path=src -- -x` for the indexed symbol `-x`.")),
            (search("src", "-x"), facts("src", dir, None), Surface::Cli, block("Run `acdd search --path=src -- -x` instead of raw text search on indexed code.")),
            (search("src", "Foo"), HookFacts { symbols: [("lib".into(), "Foo".into())].into(), ..facts("src", dir, None) }, Surface::Cli,
                block("Run `acdd search --path=src Foo` instead of raw text search on indexed code.")),
            (search("tmp", "x"), facts("tmp", HookPathSummary::default(), None), Surface::Cli, HookDecision::Allow),
            (read("a.rs", None, false), facts("a.rs", file(151, false), None), Surface::Cli, block("Run `acdd read --mode outline a.rs` (151 lines), then `--selector <Sym>` for one symbol.")),
            (read("a b.rs", None, false), facts("a b.rs", file(151, false), None), Surface::Cli, block("Run `acdd read --mode outline 'a b.rs'` (151 lines), then `--selector <Sym>` for one symbol.")),
            (read("a.rs", Some(80), false), facts("a.rs", file(151, false), None), Surface::Cli, HookDecision::Allow),
            (read("a.rs", Some(80), true), facts("a.rs", file(151, false), None), Surface::Cli, block("Run `acdd read --mode outline a.rs` (151 lines), then `--selector <Sym>` for one symbol.")),
            (read("a.rs", None, true), facts("a.rs", file(10, false), None), Surface::Mcp, block("Use `acdd_read(path=\"a.rs\", mode=\"outline\")` (10 lines), then `selector=` for one symbol.")),
            (read("a.rs", Some(81), false), facts("a.rs", file(151, true), None), Surface::Mcp, block("Use `get_doc(path_or_id=\"a.rs\", detail=\"compact\")` for this indexed document.")),
            (read("a.rs", None, false), facts("a.rs", file(150, false), None), Surface::Cli, HookDecision::Allow),
            (tree(""), facts("", dir, None), Surface::Cli, block("Run `acdd query overview` instead of listing indexed directories.")),
            (tree("src"), facts("src", dir, None), Surface::Mcp, block("Run `code_map_overview()`, then `acdd_search(query=<name>, path=\"src\")` instead of listing indexed directories.")),
            (Intent::DirectAcdd { command: "acdd lint".into(), tool: "ctx_shell".into() }, HookFacts::default(), Surface::Cli, block("Run `acdd lint` directly in Bash instead of through `ctx_shell`, which hides its structured output.")),
        ];
        for (intent, facts, surface, expected) in rows {
            assert_eq!(
                decide(
                    std::slice::from_ref(&intent),
                    &facts,
                    surface,
                    HookMode::Block
                ),
                expected,
                "{intent:?}"
            );
        }
        let advisory = decide(
            &[read("a.rs", None, false)],
            &facts("a.rs", file(500, false), None),
            Surface::Cli,
            HookMode::Advisory,
        );
        assert!(matches!(advisory, HookDecision::Advisory(_)));
        let skipped = [tree("miss"), read("a.rs", None, true)];
        let both = facts("a.rs", file(500, false), None);
        assert!(
            matches!(decide(&skipped, &both, Surface::Cli, HookMode::Block), HookDecision::Block(m) if m.contains("acdd read"))
        );
    }

    #[test]
    fn intents_and_plan_matrix() {
        let resolve = |raw: &str| (raw != "/out").then(|| raw.trim_start_matches("./").to_owned());
        let call = |tool: &str, path: Option<&str>, command: Option<&str>| ToolCall {
            tool: tool.into(),
            path: path.map(str::to_owned),
            command: command.map(str::to_owned),
            pattern: Some("Foo".into()),
            ..ToolCall::default()
        };
        let search = intents(&call("Grep", None, None), Kind::Search, &resolve);
        assert_eq!(
            plan(&search),
            (
                vec![".".to_owned()],
                vec![(".".to_owned(), "Foo".to_owned())]
            )
        );
        let bare = |tool: &str| ToolCall {
            tool: tool.into(),
            ..ToolCall::default()
        };
        assert!(intents(&bare("Grep"), Kind::Search, &resolve).is_empty());
        assert!(intents(&bare("Read"), Kind::Read, &resolve).is_empty());
        assert!(intents(&call("Read", Some("/out"), None), Kind::Read, &resolve).is_empty());
        let shell = intents(
            &call("Bash", None, Some("cat ./a b /out; rg Foo src")),
            Kind::Shell,
            &resolve,
        );
        assert_eq!(plan(&shell).0, ["a", "b", "src"]);
        let wrapped = intents(
            &call("ctx_shell", None, Some("acdd lint")),
            Kind::ShellWrapper,
            &resolve,
        );
        assert!(matches!(&wrapped[..], [Intent::DirectAcdd { tool, .. }] if tool == "ctx_shell"));
        assert!(intents(&call("Edit", None, None), Kind::Write, &resolve).is_empty());
    }

    #[test]
    fn write_decision_matrix() {
        let write = |writable, shield: Option<&str>, mode| {
            decide_write(
                "a b.rs",
                "n.build",
                writable,
                shield.map(str::to_owned),
                Surface::Cli,
                mode,
            )
        };
        assert_eq!(write(true, None, HookMode::Block), HookDecision::Allow);
        assert_eq!(
            write(true, Some("inv=X"), HookMode::Block),
            HookDecision::Advisory("pre_edit_shield for `a b.rs`: inv=X".into())
        );
        assert!(
            matches!(write(false, None, HookMode::Block), HookDecision::Block(m) if m.contains("acdd extend-scope n.build --path='a b.rs'"))
        );
        assert!(matches!(
            write(false, None, HookMode::Advisory),
            HookDecision::Advisory(_)
        ));
    }
}
