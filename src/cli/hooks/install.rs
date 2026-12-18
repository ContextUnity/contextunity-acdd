//! `acdd init --hooks`: pure settings-merge planner over the shared harness table plus the per-harness write transport.

use super::protocol::{Harness, HARNESSES};
use acdd_core::config::hooks::HookMode;
use acdd_core::fs::atomic::atomic_write_if;
use acdd_core::platform::lock::acquire_exclusive;
use anyhow::{bail, Context, Result};
use clap::ValueEnum;
use serde_json::{json, Value};
use std::{io::ErrorKind::AlreadyExists, path::Path};

/// Base commands of ACDD-owned entries (see [`is_owned`]); everything else in a settings file is foreign.
const OWNED_PRE: &str = "acdd hook pre-tool";
const OWNED_POST: &str = "acdd lint --live-edit";
/// Serializes cooperating installers; a changed on-disk revision is re-merged, never overwritten.
const INSTALL_LOCK: &str = ".acdd/hooks-install.lock";
const MERGE_ATTEMPTS: usize = 3;

/// Harness selection of `acdd init --hooks` (names match `HarnessKind`'s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum HooksTarget {
    Claude,
    Codex,
    Cursor,
    Gemini,
    Antigravity,
    All,
}

impl HooksTarget {
    fn harnesses(self) -> impl Iterator<Item = &'static Harness> {
        let name = self.to_possible_value().map(|v| v.get_name().to_owned());
        HARNESSES
            .iter()
            .filter(move |h| self == Self::All || name.as_deref() == Some(h.kind.name().as_str()))
    }
}

/// Merged settings document and whether it differs from the existing one.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Merged {
    pub doc: Value,
    pub changed: bool,
}

impl Merged {
    fn text(&self) -> Result<String> {
        Ok(format!("{}\n", serde_json::to_string_pretty(&self.doc)?))
    }
}

/// Formerly documented manual `PostToolUse` wiring argument, still recognized as ACDD-owned.
const LEGACY_POST_ARG: &str = "\"$TOOL_INPUT_FILE_PATH\"";

/// Whether `command` is exactly a generated `base [--mode <m>] [--harness <h>]` or the whole legacy post-tool wiring.
fn is_owned(command: &str, base: &str) -> bool {
    let harness = |tail: &[&str]| match tail {
        [] => true,
        ["--harness", name] => HARNESSES.iter().any(|h| h.kind.name() == *name),
        _ => false,
    };
    let mode_ok = |m| base == OWNED_PRE && serde_json::from_value::<HookMode>(json!(m)).is_ok();
    let args: Option<Vec<&str>> = command
        .strip_prefix(base)
        .filter(|r| r.is_empty() || r.starts_with(' '))
        .map(|r| r.split_whitespace().collect());
    match args.as_deref() {
        Some([LEGACY_POST_ARG]) => base == OWNED_POST,
        Some(["--mode", m, tail @ ..]) if mode_ok(m) => harness(tail),
        Some(tail) => harness(tail),
        None => false,
    }
}

/// Removes ACDD-owned commands from `entry` (flat entry or nested group): `(owned, keep)`.
fn strip_owned(entry: &mut Value, base: &str) -> (bool, bool) {
    let owned = |v: &Value| {
        v.get("command")
            .and_then(Value::as_str)
            .is_some_and(|c| is_owned(c, base))
    };
    if owned(entry) {
        return (true, false);
    }
    let Some(inner) = entry.get_mut("hooks").and_then(Value::as_array_mut) else {
        return (false, true);
    };
    let before = inner.len();
    inner.retain(|h| !owned(h));
    let removed = inner.len() < before;
    (removed, !(removed && inner.is_empty()))
}

/// Replaces every owned entry of `list` with one `desired` entry at the first owned position (appended when none).
fn upsert(list: &mut Vec<Value>, base: &str, desired: Value) {
    let (mut first, mut kept) = (None, Vec::new());
    for mut entry in std::mem::take(list) {
        let (owned, keep) = strip_owned(&mut entry, base);
        if owned && first.is_none() {
            first = Some(kept.len());
        }
        if keep {
            kept.push(entry);
        }
    }
    kept.insert(first.unwrap_or(kept.len()), desired);
    *list = kept;
}

/// Merges the ACDD pre-tool and post-tool entries into `existing` settings JSON (`None`: the file is absent),
/// preserving every foreign key and hook. Errors on empty, malformed or mistyped existing content.
pub(super) fn merge(
    harness: &Harness,
    existing: Option<&str>,
    mode: Option<HookMode>,
) -> Result<Merged> {
    let mut doc: Value = existing.map_or_else(
        || Ok(json!({})),
        |raw| serde_json::from_str(raw).context("malformed JSON"),
    )?;
    let before = doc.clone();
    let object = doc
        .as_object_mut()
        .context("top-level value is not an object")?;
    if !harness.nested {
        object.entry("version").or_insert(json!(1));
    }
    let name = harness.kind.name();
    let mode_flag = mode
        .map(|m| serde_json::to_string(&m))
        .transpose()?
        .map_or_else(String::new, |m| format!(" --mode {}", m.trim_matches('"')));
    let container = harness.container;
    let hooks = object
        .entry(container)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .with_context(|| format!("`{container}` is not an object"))?;
    let entries = [
        (
            harness.pre,
            harness.pre_matcher,
            OWNED_PRE,
            format!("{OWNED_PRE}{mode_flag} --harness {name}"),
        ),
        (
            harness.post,
            harness.post_matcher,
            OWNED_POST,
            format!("{OWNED_POST} --harness {name}"),
        ),
    ];
    for (events, matcher, base, command) in entries {
        let event = events[0];
        let list = hooks
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .with_context(|| format!("`{container}.{event}` is not an array"))?;
        let desired = if harness.nested {
            json!({ "matcher": matcher, "hooks": [{ "type": "command", "command": command }] })
        } else {
            json!({ "matcher": matcher, "command": command })
        };
        upsert(list, base, desired);
    }
    let changed = doc != before;
    Ok(Merged { doc, changed })
}

/// Installs (or, with `dry_run`, only plans) the hooks of `target` under `root`: one status row per harness
/// (`created`, `updated`, `unchanged`, `snippet`, or `error`) and the number of failed harnesses.
pub(in crate::cli) fn run(
    root: &Path,
    target: HooksTarget,
    mode: Option<HookMode>,
    dry_run: bool,
) -> (Value, usize) {
    let rows: Vec<Value> = target
        .harnesses()
        .map(|harness| {
            let (name, path) = (harness.kind.name(), harness.dest);
            match install_one(root, harness, mode, dry_run) {
                Ok((status, content)) => json!({ "harness": name, "status": status, "path": path, "content": content }),
                Err(err) => json!({ "harness": name, "status": "error", "path": path, "error": format!("{err:#}") }),
            }
        })
        .collect();
    let failed = rows.iter().filter(|r| r["status"] == "error").count();
    (
        json!({ "harnesses": rows, "dry_run": dry_run, "failed": failed }),
        failed,
    )
}

/// Human report of [`run`]: one status line per harness, then the document a snippet or dry run produced as
/// copyable JSON.
pub(in crate::cli) fn render(report: &Value) -> String {
    let field = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let rows = report["harnesses"].as_array().into_iter().flatten();
    rows.map(|row| {
        let status = field(row, "status");
        let mut out = format!(
            "{}: {status} ({})",
            field(row, "harness"),
            field(row, "path")
        );
        if status == "snippet" {
            out.push_str(" - paste into the file");
        }
        if status == "error" {
            out.push_str(&format!(" - {}", field(row, "error")));
        } else if !row["content"].is_null() {
            out.push_str(&format!("\n{:#}", row["content"]));
        }
        out
    })
    .collect::<Vec<_>>()
    .join("\n")
}

/// `(status, document shown)` of one harness: the merged document for dry runs and snippets, `null` otherwise.
fn install_one(
    root: &Path,
    harness: &Harness,
    mode: Option<HookMode>,
    dry_run: bool,
) -> Result<(&'static str, Value)> {
    if !harness.native {
        return Ok(("snippet", merge(harness, None, mode)?.doc));
    }
    let (config, path) = (harness.dest, root.join(harness.dest));
    let read = || match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("read {config}")),
    };
    let _lock = (!dry_run)
        .then(|| acquire_exclusive(&root.join(INSTALL_LOCK)))
        .transpose()?;
    for _ in 0..MERGE_ATTEMPTS {
        let existing = read()?;
        let merged =
            merge(harness, existing.as_deref(), mode).with_context(|| config.to_owned())?;
        if !merged.changed {
            return Ok(("unchanged", Value::Null));
        }
        let status = if existing.is_some() {
            "updated"
        } else {
            "created"
        };
        if dry_run {
            return Ok((status, merged.doc));
        }
        // Staged first, published only over the merged revision (never replacing a file created meanwhile);
        // a concurrent editor's save is re-merged instead.
        let unchanged = || Ok(read()? == existing);
        match atomic_write_if(
            &path,
            merged.text()?.as_bytes(),
            existing.is_none(),
            &unchanged,
        ) {
            Ok(true) => return Ok((status, Value::Null)),
            Ok(false) => {}
            Err(err)
                if err
                    .downcast_ref::<std::io::Error>()
                    .map(std::io::Error::kind)
                    == Some(AlreadyExists) => {}
            Err(err) => return Err(err),
        }
    }
    bail!("{config} kept changing while merging")
}

#[cfg(test)]
mod tests {
    use super::super::protocol::HarnessKind;
    use super::*;

    type Row<'a> = (
        Option<&'a str>,
        Option<HookMode>,
        &'a [&'a str],
        &'a [&'a str],
    );

    fn harness(kind: HarnessKind) -> &'static Harness {
        HARNESSES.iter().find(|h| h.kind == kind).unwrap()
    }

    fn commands(doc: &Value, container: &str, event: &str) -> Vec<String> {
        doc[container][event]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
            .map(|h| h["command"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn merge_planner_matrix() {
        let claude = harness(HarnessKind::Claude);
        let foreign = r#"{"model":"x","hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"lint.sh"}]}],"Stop":[]}}"#;
        let stale = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"acdd hook pre-tool --mode advisory --harness claude"},{"type":"command","command":"keep.sh"}]}],"PostToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"acdd lint --live-edit"}]}]}}"#;
        // User hooks sharing an ACDD command prefix stay; the legacy documented wiring is replaced.
        let lookalike = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"acdd hook pre-tool --harness claude --verbose"},{"type":"command","command":"acdd hook pre-tool --harness claude --harness claude"}]}],"PostToolUse":[{"matcher":"Edit","hooks":[{"type":"command","command":"acdd lint --live-editor-wrapper"},{"type":"command","command":"acdd lint --live-edit \"$TOOL_INPUT_FILE_PATH\""},{"type":"command","command":"acdd lint --live-edit src/custom.rs"},{"type":"command","command":"acdd lint --live-edit --harness claude \"$TOOL_INPUT_FILE_PATH\""}]}]}}"#;
        let post = &["acdd lint --live-edit --harness claude"];
        // (existing, mode, expected PreToolUse commands, expected PostToolUse commands)
        let rows: [Row; 4] = [
            (
                Some(lookalike),
                None,
                &[
                    "acdd hook pre-tool --harness claude --verbose",
                    "acdd hook pre-tool --harness claude --harness claude",
                    "acdd hook pre-tool --harness claude",
                ],
                &[
                    "acdd lint --live-edit --harness claude",
                    "acdd lint --live-editor-wrapper",
                    "acdd lint --live-edit src/custom.rs",
                    "acdd lint --live-edit --harness claude \"$TOOL_INPUT_FILE_PATH\"",
                ],
            ),
            (None, None, &["acdd hook pre-tool --harness claude"], post),
            (
                Some(foreign),
                Some(HookMode::Block),
                &[
                    "lint.sh",
                    "acdd hook pre-tool --mode block --harness claude",
                ],
                post,
            ),
            (
                Some(stale),
                Some(HookMode::Block),
                &[
                    "acdd hook pre-tool --mode block --harness claude",
                    "keep.sh",
                ],
                post,
            ),
        ];
        for (existing, mode, pre, post) in rows {
            let merged = merge(claude, existing, mode).unwrap();
            assert!(merged.changed, "{existing:?}");
            assert_eq!(commands(&merged.doc, "hooks", "PreToolUse"), pre);
            assert_eq!(commands(&merged.doc, "hooks", "PostToolUse"), post);
            let again = merge(claude, Some(&merged.text().unwrap()), mode).unwrap();
            assert_eq!(
                (again.changed, &again.doc),
                (false, &merged.doc),
                "idempotent {existing:?}"
            );
        }
        let kept = merge(claude, Some(foreign), None).unwrap().doc;
        assert_eq!(
            (&kept["model"], &kept["hooks"]["Stop"]),
            (&json!("x"), &json!([]))
        );
        // Flat (Cursor) and named-group (Antigravity) shapes.
        let flat = merge(harness(HarnessKind::Cursor), None, None).unwrap().doc;
        assert_eq!(flat["version"], 1);
        assert_eq!(
            flat["hooks"]["postToolUse"][0]["command"],
            "acdd lint --live-edit --harness cursor"
        );
        let group = merge(
            harness(HarnessKind::Antigravity),
            Some(r#"{"mine":{"Stop":[]}}"#),
            Some(HookMode::Advisory),
        )
        .unwrap()
        .doc;
        assert_eq!(group["mine"], json!({"Stop": []}));
        assert_eq!(
            commands(&group, "acdd", "PreToolUse"),
            ["acdd hook pre-tool --mode advisory --harness antigravity"]
        );
        assert_eq!(
            commands(&group, "acdd", "PostToolUse"),
            ["acdd lint --live-edit --harness antigravity"]
        );
        // Existing files must parse: absent is the only empty case.
        for bad in [
            "",
            "  \n",
            "not json",
            "[]",
            r#"{"hooks":[]}"#,
            r#"{"hooks":{"PreToolUse":{}}}"#,
        ] {
            assert!(merge(claude, Some(bad), None).is_err(), "{bad:?}");
        }
    }
}
