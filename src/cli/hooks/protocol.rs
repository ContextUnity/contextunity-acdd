//! Harness envelope codec: native PreToolUse/BeforeTool requests in, native verdicts out (pure, no I/O).

use serde_json::{json, Map, Value};

const TOOL_KEYS: &[&str] = &["tool_name", "toolName", "tool", "name"];
const INPUT_KEYS: &[&str] = &["tool_input", "toolInput", "input", "parameters", "args"];
const PATH_KEYS: &[&str] = &[
    "file_path",
    "Path",
    "path",
    "absolute_path",
    "dir_path",
    "target_directory",
];
const PATTERN_KEYS: &[&str] = &["pattern", "query"];
const COMMAND_KEYS: &[&str] = &["command", "cmd", "CommandLine"];
const EVENT_KEYS: &[&str] = &["hook_event_name", "hookEventName"];
const SESSION_KEYS: &[&str] = &[
    "session_id",
    "sessionId",
    "conversationId",
    "conversation_id",
    "thread_id",
    "threadId",
];
const PATCH_FILE_MARKERS: &[&str] = &[
    "*** Add File: ",
    "*** Update File: ",
    "*** Delete File: ",
    "*** Move to: ",
];

/// Harnesses `acdd hook pre-tool --harness <kind>` speaks natively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum HarnessKind {
    Claude,
    Codex,
    Cursor,
    Gemini,
    /// Antigravity: `PreToolUse`/`PostToolUse` with a nested `toolCall {name, args}` envelope.
    Antigravity,
}

impl HarnessKind {
    /// Command-line name (`--harness <name>`, `init --hooks <name>`).
    pub(super) fn name(self) -> String {
        clap::ValueEnum::to_possible_value(&self)
            .map_or_else(String::new, |v| v.get_name().to_owned())
    }
}

/// Tool-hook phase a decoded envelope's event belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HookPhase {
    Pre,
    Post,
}

/// One harness row: the `hook_event_name` values of its pre-tool and post-tool phases (the first of each is the
/// canonical name an installer registers) plus the installer columns.
pub(super) struct Harness {
    pub kind: HarnessKind,
    pub pre: &'static [&'static str],
    pub post: &'static [&'static str],
    /// Project JSON hook file of the harness.
    pub dest: &'static str,
    /// `acdd init --hooks` merges into `dest` (else it prints a copyable snippet to paste there).
    pub native: bool,
    /// Top-level key holding the event lists (`hooks`; a named hook group for Antigravity).
    pub container: &'static str,
    /// Entries nest as `{matcher, hooks: [{type, command}]}` groups (else flat `{matcher, command}`).
    pub nested: bool,
    /// Tool matchers of the registered pre-tool and post-tool entries, in the harness's own syntax.
    pub pre_matcher: &'static str,
    pub post_matcher: &'static str,
}

/// Shared harness table (decoder event names and installer columns).
pub(super) const HARNESSES: &[Harness] = &[
    Harness {
        kind: HarnessKind::Claude,
        pre: &["PreToolUse"],
        post: &["PostToolUse"],
        dest: ".claude/settings.json",
        native: true,
        container: "hooks",
        nested: true,
        pre_matcher: "Read|Grep|Glob|Bash|Edit|Write|MultiEdit|mcp__.*__ctx_(read|tree|shell)",
        post_matcher: "Edit|Write|MultiEdit",
    },
    Harness {
        kind: HarnessKind::Codex,
        pre: &["PreToolUse"],
        post: &["PostToolUse"],
        dest: ".codex/hooks.json",
        native: false,
        container: "hooks",
        nested: true,
        pre_matcher: "Bash|apply_patch|mcp__.*__ctx_(read|tree|shell)",
        post_matcher: "apply_patch",
    },
    Harness {
        kind: HarnessKind::Cursor,
        pre: &["preToolUse", "beforeShellExecution", "beforeReadFile"],
        post: &["postToolUse", "afterShellExecution", "afterFileEdit"],
        dest: ".cursor/hooks.json",
        native: true,
        container: "hooks",
        nested: false,
        pre_matcher: "Shell|Read|Grep|Write|ctx_read|ctx_tree|ctx_shell",
        post_matcher: "Write",
    },
    Harness {
        kind: HarnessKind::Gemini,
        pre: &["BeforeTool"],
        post: &["AfterTool"],
        dest: ".gemini/settings.json",
        native: true,
        container: "hooks",
        nested: true,
        pre_matcher:
            "read_file|grep_search|search_file_content|glob|list_directory|run_shell_command|replace|write_file|mcp_.*_ctx_(read|tree|shell)",
        post_matcher: "replace|write_file",
    },
    Harness {
        kind: HarnessKind::Antigravity,
        pre: &["PreToolUse"],
        post: &["PostToolUse"],
        dest: ".agents/hooks.json",
        native: false,
        container: "acdd",
        nested: true,
        pre_matcher: "read_file|run_command|edit_file|write_file|ctx_read|ctx_tree|ctx_shell",
        post_matcher: "edit_file|write_file",
    },
];

/// Cursor's dedicated events carry the call at the top level: event name and implied tool.
const TOP_LEVEL_EVENTS: &[(&str, &str)] = &[
    ("beforeShellExecution", "shell"),
    ("afterShellExecution", "shell"),
    ("beforeReadFile", "read"),
    ("afterFileEdit", "edit"),
];

/// Verdict of one hook evaluation, ordered by severity.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum HookDecision {
    Allow,
    Advisory(String),
    Block(String),
}

/// Harness-neutral view of one tool invocation.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ToolCall {
    pub tool: String,
    /// Phase of the envelope's event (`None` for eventless envelopes).
    pub phase: Option<HookPhase>,
    /// Harness-normalized session identifier when carried by the envelope.
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub path: Option<String>,
    pub pattern: Option<String>,
    pub command: Option<String>,
    pub limit: Option<u64>,
    /// Text output of the tool (PostToolUse envelopes that carry one).
    pub result: Option<String>,
    /// Files named by an `apply_patch` style patch body.
    pub patch_paths: Vec<String>,
}

/// First present (non-null) `keys` field of `object` converted by `typed`: `Some(None)` when absent, `None`
/// when it holds another type.
fn field<'a, T>(
    object: &'a Value,
    keys: &[&str],
    typed: fn(&'a Value) -> Option<T>,
) -> Option<Option<T>> {
    keys.iter()
        .find_map(|key| object.get(*key).filter(|v| !v.is_null()))
        .map_or(Some(None), |value| typed(value).map(Some))
}

fn text(object: &Value, keys: &[&str]) -> Option<Option<String>> {
    Some(field(object, keys, Value::as_str)?.map(str::to_owned))
}

fn patch_paths(command: &str) -> Vec<String> {
    command
        .lines()
        .filter_map(|line| {
            PATCH_FILE_MARKERS
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
        })
        .map(|path| path.trim().to_owned())
        .collect()
}

/// Decode a tool-hook envelope with its event phase (`harness` restricts the recognized event names to its own;
/// `None` recognizes every harness's); `None` when the envelope is malformed, names an unrecognized event,
/// carries no object input, or holds a mistyped field.
pub(super) fn decode(raw: &str, harness: Option<HarnessKind>) -> Option<ToolCall> {
    let envelope: Value = serde_json::from_str(raw).ok()?;
    let event = field(&envelope, EVENT_KEYS, Value::as_str)?;
    let phase = match event {
        Some(event) => Some(
            HARNESSES
                .iter()
                .filter(|h| harness.is_none_or(|selected| selected == h.kind))
                .find_map(|Harness { pre, post, .. }| {
                    (pre.contains(&event).then_some(HookPhase::Pre))
                        .or_else(|| post.contains(&event).then_some(HookPhase::Post))
                })?,
        ),
        None => None,
    };
    let top_level = TOP_LEVEL_EVENTS
        .iter()
        .find(|(name, _)| event == Some(*name));
    // Antigravity nests the call as `toolCall {name, args}`.
    let nested = envelope.get("toolCall").unwrap_or(&envelope);
    let (tool, input) = match top_level {
        Some((_, tool)) => ((*tool).to_owned(), &envelope),
        None => (
            text(nested, TOOL_KEYS)??,
            INPUT_KEYS.iter().find_map(|key| nested.get(*key))?,
        ),
    };
    input.is_object().then_some(())?;
    let command = text(input, COMMAND_KEYS)?;
    let limit = match field(input, &["limit"], Value::as_u64)? {
        Some(limit) => Some(limit),
        None => {
            let start = field(input, &["StartLine", "start_line"], Value::as_u64)?;
            let end = field(input, &["EndLine", "end_line"], Value::as_u64)?;
            match (start, end) {
                (Some(s), Some(e)) if e >= s => Some(e.saturating_sub(s).saturating_add(1)),
                _ => None,
            }
        }
    };
    Some(ToolCall {
        tool,
        phase,
        session_id: text(&envelope, SESSION_KEYS)?,
        cwd: text(&envelope, &["cwd"])?,
        path: text(input, PATH_KEYS)?,
        pattern: text(input, PATTERN_KEYS)?,
        patch_paths: command.as_deref().map(patch_paths).unwrap_or_default(),
        command,
        limit,
        result: envelope
            .get("result")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

fn native(kind: HarnessKind, deny: bool, message: &str) -> Value {
    match kind {
        HarnessKind::Claude | HarnessKind::Codex if deny => json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": message } }),
        HarnessKind::Claude | HarnessKind::Codex => json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse", "additionalContext": message } }),
        HarnessKind::Cursor => json!({ "permission": if deny { "deny" } else { "allow" },
            "user_message": message, "agent_message": message }),
        HarnessKind::Gemini if deny => json!({ "decision": "deny", "reason": message }),
        HarnessKind::Gemini => json!({ "systemMessage": message }),
        HarnessKind::Antigravity => {
            json!({ "decision": if deny { "deny" } else { "allow" }, "reason": message })
        }
    }
}

/// Encode a PostToolUse advisory as `kind`'s native additional-context response; Antigravity has no such field, so
/// the advisory is appended to the tool `result` it replaces.
pub(in crate::cli) fn encode_post(
    kind: HarnessKind,
    message: &str,
    result: Option<&str>,
) -> String {
    let context = |event| json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": message } });
    match kind {
        HarnessKind::Claude | HarnessKind::Codex => context("PostToolUse"),
        HarnessKind::Gemini => context("AfterTool"),
        HarnessKind::Cursor => json!({ "additional_context": message }),
        HarnessKind::Antigravity => {
            json!({ "overwriteResult": format!("{}\n{message}", result.unwrap_or_default()) })
        }
    }
    .to_string()
}

/// Encode `decision` as one stdout JSON in `harness`'s native verdict shape (every harness's keys when `None`);
/// `None` allows silently.
pub(super) fn encode(decision: &HookDecision, harness: Option<HarnessKind>) -> Option<String> {
    let (deny, message) = match decision {
        HookDecision::Allow => return None,
        HookDecision::Advisory(message) => (false, message),
        HookDecision::Block(message) => (true, message),
    };
    let kinds = harness.map_or_else(|| HARNESSES.iter().map(|h| h.kind).collect(), |k| vec![k]);
    let mut verdict = Map::new();
    for kind in kinds {
        if let Value::Object(fields) = native(kind, deny, message) {
            verdict.extend(fields);
        }
    }
    Some(Value::Object(verdict).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use HarnessKind::{Antigravity, Claude, Codex, Cursor, Gemini};

    /// `fields` are `cwd`, `path`, `pattern`, `command` (`""` is absent).
    fn call(tool: &str, fields: [&str; 4]) -> ToolCall {
        let field = |i: usize| Some(fields[i].to_owned()).filter(|f| !f.is_empty());
        ToolCall {
            tool: tool.into(),
            cwd: field(0),
            path: field(1),
            pattern: field(2),
            command: field(3),
            ..ToolCall::default()
        }
    }

    #[test]
    fn decode_native_requests_matrix() {
        let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-a\n+b\n*** Add File: b.rs\n*** End Patch";
        let codex =
            json!({"hook_event_name": "PreToolUse", "tool_name": "apply_patch", "cwd": "/ws",
            "tool_input": {"command": patch}})
            .to_string();
        let ev = |event, tool, input: &str| {
            format!(r#"{{"hook_event_name":"{event}","tool_name":"{tool}","tool_input":{input}}}"#)
        };
        let at = |phase, call| {
            Some(ToolCall {
                phase: Some(phase),
                ..call
            })
        };
        let rows = [
            (r#"{"tool_name":"Read","tool_input":{"file_path":"a.rs","limit":50}}"#.to_owned(), None,
                Some(ToolCall { limit: Some(50), ..call("Read", ["", "a.rs", "", ""]) })),
            (r#"{"toolName":"ctx_read","toolInput":{"path":"b.rs","limit":null}}"#.to_owned(), None, Some(call("ctx_read", ["", "b.rs", "", ""]))),
            (r#"{"hook_event_name":"PreToolUse","tool_name":"Grep","cwd":"/ws/sub","tool_input":{"pattern":"x"}}"#.to_owned(),
                Some(Claude), at(HookPhase::Pre, call("Grep", ["/ws/sub", "", "x", ""]))),
            (ev("PreToolUse", "Grep", "null"), Some(Claude), None),
            (ev("PreToolUse", "Grep", r#"{"pattern":"x","path":7}"#), None, None),
            (ev("PreToolUse", "Read", r#"{"file_path":"a.rs","limit":"5"}"#), None, None),
            (ev("PostToolUse", "Read", "{}"), None, at(HookPhase::Post, call("Read", ["", "", "", ""]))),
            (ev("AfterTool", "read_file", "{}"), Some(Gemini), at(HookPhase::Post, call("read_file", ["", "", "", ""]))),
            (ev("Notification", "Read", "{}"), None, None),
            (ev("BeforeTool", "grep_search", r#"{"dir_path":"src"}"#), Some(Claude), None),
            (codex, Some(Codex), at(HookPhase::Pre, ToolCall { patch_paths: vec!["src/a.rs".into(), "b.rs".into()],
                ..call("apply_patch", ["/ws", "", "", patch]) })),
            (r#"{"hook_event_name":"beforeShellExecution","command":"cat a","cwd":"/ws"}"#.to_owned(), Some(Cursor),
                at(HookPhase::Pre, call("shell", ["/ws", "", "", "cat a"]))),
            (r#"{"hook_event_name":"afterFileEdit","file_path":"a.rs"}"#.to_owned(), Some(Cursor), at(HookPhase::Post, call("edit", ["", "a.rs", "", ""]))),
            (ev("BeforeTool", "mcp_lean-ctx_ctx_read", r#"{"file_path":"a.rs"}"#), Some(Gemini),
                at(HookPhase::Pre, call("mcp_lean-ctx_ctx_read", ["", "a.rs", "", ""]))),
            (r#"{"hookEventName":"PreToolUse","cwd":"/ws","toolCall":{"name":"run_command","args":{"CommandLine":"cat a"}}}"#.to_owned(), Some(Antigravity), at(HookPhase::Pre, call("run_command", ["/ws", "", "", "cat a"]))),
            (r#"{"hookEventName":"PostToolUse","result":"ok","toolCall":{"name":"edit_file","args":{"Path":"a.rs"}}}"#.to_owned(), Some(Antigravity), at(HookPhase::Post, ToolCall { result: Some("ok".into()), ..call("edit_file", ["", "a.rs", "", ""]) })),
            (r#"{"hookEventName":"PreToolUse","toolCall":{"name":"read_file"}}"#.to_owned(), Some(Antigravity), None),
            (r#"{"tool_name":"Read"}"#.to_owned(), None, None),
            ("not json".to_owned(), None, None),
        ];
        for (raw, harness, expected) in rows {
            assert_eq!(decode(&raw, harness), expected, "{raw}");
        }
    }

    #[test]
    fn encode_native_verdict_matrix() {
        let (block, note) = (
            HookDecision::Block("use acdd".into()),
            HookDecision::Advisory("note".into()),
        );
        assert_eq!(encode(&HookDecision::Allow, None), None);
        let parse =
            |d: &HookDecision, h| serde_json::from_str::<Value>(&encode(d, h).unwrap()).unwrap();
        for (harness, decision, key, expected) in [
            (
                Some(Claude),
                &block,
                "/hookSpecificOutput/permissionDecision",
                "deny",
            ),
            (
                Some(Codex),
                &note,
                "/hookSpecificOutput/additionalContext",
                "note",
            ),
            (Some(Cursor), &block, "/permission", "deny"),
            (Some(Cursor), &note, "/agent_message", "note"),
            (Some(Gemini), &block, "/decision", "deny"),
            (Some(Gemini), &note, "/systemMessage", "note"),
            (Some(Antigravity), &block, "/decision", "deny"),
            (Some(Antigravity), &note, "/reason", "note"),
            (
                None,
                &block,
                "/hookSpecificOutput/permissionDecisionReason",
                "use acdd",
            ),
            (None, &block, "/decision", "deny"),
            (None, &note, "/permission", "allow"),
        ] {
            assert_eq!(
                parse(decision, harness).pointer(key),
                Some(&json!(expected)),
                "{harness:?} {key}"
            );
        }
        assert!(parse(&note, Some(Gemini)).get("decision").is_none());
        for (kind, key, expected) in [
            (Claude, "/hookSpecificOutput/hookEventName", "PostToolUse"),
            (Codex, "/hookSpecificOutput/hookEventName", "PostToolUse"),
            (Gemini, "/hookSpecificOutput/hookEventName", "AfterTool"),
            (Cursor, "/additional_context", "advice"),
            (Antigravity, "/overwriteResult", "was\nadvice"),
        ] {
            let post: Value =
                serde_json::from_str(&encode_post(kind, "advice", Some("was"))).unwrap();
            assert_eq!(post.pointer(key), Some(&json!(expected)), "{kind:?}");
        }
    }
}
