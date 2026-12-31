//! Fail-closed `SecurityFence` PreToolUse detector blocking secret-store CLI and path access.

use super::guard::{GuardPolicyKind, GuardedVerdict, RuleClass};
use super::protocol::{HookDecision, ToolCall};
use super::shell;
use acdd_core::config::hooks::ToolMatcherKind as Kind;
use std::borrow::Cow;

const RULE_ID: &str = "sec.secret_store_access";

/// Secret-store CLIs unconditionally blocked across all shell tools.
const BLOCKED_CLIS: &[&str] = &[
    "gopass",
    "pass",
    "secret-tool",
    "gpg",
    "gpg2",
    "kwallet-query",
    "op",
    "bw",
];

/// macOS `security` subcommands that read or dump keychain entries.
const BLOCKED_SECURITY_SUBCOMMANDS: &[(&str, &str)] = &[
    ("find-generic-password", "security find-generic-password"),
    ("find-internet-password", "security find-internet-password"),
    ("dump-keychain", "security dump-keychain"),
];

/// Directory/file secret-store path markers matched at path-segment boundaries.
const SENSITIVE_PATH_MARKERS: &[&str] = &[
    ".local/share/gopass",
    ".config/gopass",
    ".password-store",
    ".gnupg",
    ".aws/credentials",
    ".config/acdd-gw/secrets",
];

/// Prefix secret-store path markers (e.g. `.ssh/id_rsa`, `.ssh/id_ed25519`).
const SENSITIVE_PREFIX_MARKERS: &[&str] = &[".ssh/id_"];

const SUBSHELL_PROGRAMS: &[&str] = &["sh", "bash", "zsh", "dash", "fish"];

/// Evaluates fail-closed security fence rules before workspace confinement and index lookups.
pub(super) fn evaluate(call: &ToolCall, kind: Kind) -> Option<GuardedVerdict> {
    for raw in call.path.iter().chain(&call.patch_paths).chain(&call.cwd) {
        if let Some(marker) = match_sensitive_path(raw) {
            return Some(block_verdict(format!(
                "Blocked by `{RULE_ID}`: direct access to secret store path `{marker}` is prohibited."
            )));
        }
    }
    if matches!(kind, Kind::Shell | Kind::ShellWrapper) {
        if let Some(command) = call.command.as_deref() {
            if let Some(reason) = inspect_shell_command(command, 0) {
                return Some(block_verdict(reason));
            }
        }
    }
    None
}

fn block_verdict(message: String) -> GuardedVerdict {
    GuardedVerdict {
        rule_id: RULE_ID,
        rule_class: RuleClass::SecurityFence,
        scope_key: "security".to_owned(),
        policy: GuardPolicyKind::Bypass,
        decision: HookDecision::Block(message),
    }
}

fn inspect_shell_command(command: &str, depth: u8) -> Option<String> {
    shell::segments(command)
        .iter()
        .find_map(|segment| inspect_segment(segment, depth))
}

fn inspect_segment(segment: &shell::ShellSegment, depth: u8) -> Option<String> {
    if let Some((program, args)) = shell::split_command(&segment.words) {
        if let Some(cli) = match_blocked_cli(program, args) {
            return Some(format!(
                "Blocked by `{RULE_ID}`: secret store CLI `{cli}` is prohibited."
            ));
        }
        if depth == 0 && SUBSHELL_PROGRAMS.contains(&program) {
            if let Some(reason) = subshell_command_arg(args)
                .and_then(|nested| inspect_shell_command(nested, depth + 1))
            {
                return Some(reason);
            }
        }
    }
    segment
        .words
        .iter()
        .chain(&segment.inputs)
        .find_map(|token| match_sensitive_path(token))
        .map(|marker| {
            format!(
                "Blocked by `{RULE_ID}`: direct access to secret store path `{marker}` is prohibited."
            )
        })
}

fn subshell_command_arg(args: &[String]) -> Option<&str> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if matches!(arg.as_str(), "-c" | "-lc" | "-cl") {
            return iter.next().map(String::as_str);
        }
    }
    None
}

fn match_blocked_cli(program: &str, args: &[String]) -> Option<&'static str> {
    if let Some(&cli) = BLOCKED_CLIS.iter().find(|&&c| c == program) {
        return Some(cli);
    }
    if program == "security" {
        return BLOCKED_SECURITY_SUBCOMMANDS
            .iter()
            .find(|&&(sub, _)| args.iter().any(|a| a == sub))
            .map(|&(_, label)| label);
    }
    None
}

fn match_sensitive_path(raw: &str) -> Option<&'static str> {
    let normalized: Cow<'_, str> = if raw.contains('\\') {
        raw.replace('\\', "/").into()
    } else {
        raw.into()
    };
    let path = normalized.as_ref();
    if matches_run_user_gnupg(path) {
        return Some("/run/user/.../gnupg");
    }
    SENSITIVE_PATH_MARKERS
        .iter()
        .copied()
        .find(|&marker| has_bounded_marker(path, marker, true))
        .or_else(|| {
            SENSITIVE_PREFIX_MARKERS
                .iter()
                .copied()
                .find(|&prefix| has_bounded_marker(path, prefix, false))
        })
}

fn has_bounded_marker(haystack: &str, needle: &str, require_end_boundary: bool) -> bool {
    let mut offset = 0;
    while let Some(rel) = haystack[offset..].find(needle) {
        let start = offset + rel;
        let end = start + needle.len();
        let start_ok = start == 0 || matches!(haystack.as_bytes()[start - 1], b'/' | b'=' | b':');
        let end_ok = !require_end_boundary
            || end == haystack.len()
            || matches!(haystack.as_bytes()[end], b'/' | b'*' | b':');
        if start_ok && end_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

fn matches_run_user_gnupg(path: &str) -> bool {
    let prefix = "/run/user/";
    let mut offset = 0;
    while let Some(rel) = path[offset..].find(prefix) {
        let start = offset + rel;
        let start_ok = start == 0 || matches!(path.as_bytes()[start - 1], b'=' | b':');
        if start_ok {
            let after = &path[start + prefix.len()..];
            if let Some((uid, rest)) = after.split_once('/') {
                if !uid.is_empty()
                    && (rest == "gnupg" || rest.starts_with("gnupg/") || rest.starts_with("gnupg*"))
                {
                    return true;
                }
            }
        }
        offset = start + prefix.len();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell_call(tool: &str, command: &str) -> ToolCall {
        ToolCall {
            tool: tool.to_owned(),
            command: Some(command.to_owned()),
            ..ToolCall::default()
        }
    }

    fn path_call(tool: &str, path: &str) -> ToolCall {
        ToolCall {
            tool: tool.to_owned(),
            path: Some(path.to_owned()),
            ..ToolCall::default()
        }
    }

    #[test]
    fn secret_store_cli_and_path_matrix() {
        let rows: &[(Kind, ToolCall, Option<&str>)] = &[
            // Blocked secret-store CLIs across shell tools, env prefixes, chains, full paths, subshells.
            (
                Kind::Shell,
                shell_call("bash", "gopass ls"),
                Some("`gopass`"),
            ),
            (
                Kind::ShellWrapper,
                shell_call("ctx_shell", "gopass show api/key"),
                Some("`gopass`"),
            ),
            (
                Kind::Shell,
                shell_call("run_command", "FOO=1 /usr/bin/gopass ls"),
                Some("`gopass`"),
            ),
            (
                Kind::Shell,
                shell_call("shell", "true && env BAR=2 pass show work"),
                Some("`pass`"),
            ),
            (
                Kind::Shell,
                shell_call("run_shell_command", "secret-tool lookup service acdd"),
                Some("`secret-tool`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "gpg --decrypt secret.gpg"),
                Some("`gpg`"),
            ),
            (Kind::Shell, shell_call("bash", "gpg2 -K"), Some("`gpg2`")),
            (
                Kind::Shell,
                shell_call("bash", "kwallet-query -l kdewallet"),
                Some("`kwallet-query`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "op item get db"),
                Some("`op`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "bw get password prod"),
                Some("`bw`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "security find-generic-password -s svc"),
                Some("`security find-generic-password`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "security find-internet-password -s host"),
                Some("`security find-internet-password`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "security dump-keychain -d"),
                Some("`security dump-keychain`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "sh -c 'gopass ls'"),
                Some("`gopass`"),
            ),
            // Blocked secret-store paths across read/search/tree/shell tools and home notations.
            (
                Kind::ReadWrapper,
                path_call("ctx_read", "~/.local/share/gopass/stores/root/a.gpg"),
                Some("`.local/share/gopass`"),
            ),
            (
                Kind::Read,
                path_call("read_file", "$HOME/.config/gopass/config"),
                Some("`.config/gopass`"),
            ),
            (
                Kind::Search,
                path_call("Grep", "${HOME}/.password-store"),
                Some("`.password-store`"),
            ),
            (
                Kind::Read,
                path_call("read_file", "/home/u/.gnupg/secring.gpg"),
                Some("`.gnupg`"),
            ),
            (
                Kind::Tree,
                path_call("ctx_tree", "/run/user/1000/gnupg"),
                Some("`/run/user/.../gnupg`"),
            ),
            (
                Kind::Read,
                path_call("Read", "/Users/alice/.ssh/id_ed25519"),
                Some("`.ssh/id_`"),
            ),
            (
                Kind::Read,
                path_call("Read", "~/.aws/credentials"),
                Some("`.aws/credentials`"),
            ),
            (
                Kind::Read,
                path_call("Read", "/home/u/.config/acdd-gw/secrets/token"),
                Some("`.config/acdd-gw/secrets`"),
            ),
            (
                Kind::Shell,
                shell_call("bash", "cat < ~/.gnupg/secring.gpg"),
                Some("`.gnupg`"),
            ),
            (
                Kind::Shell,
                shell_call("run_command", "ls -la /run/user/1000/gnupg/S.gpg-agent"),
                Some("`/run/user/.../gnupg`"),
            ),
            // Allowed normal commands and paths.
            (
                Kind::Shell,
                shell_call("bash", "security verify-cert -c cert.pem"),
                None,
            ),
            (Kind::Shell, shell_call("bash", "cargo test --lib"), None),
            (
                Kind::ShellWrapper,
                shell_call("ctx_shell", "acdd lint"),
                None,
            ),
            (
                Kind::Read,
                path_call("read_file", "src/cli/hooks/security.rs"),
                None,
            ),
            (Kind::Read, path_call("Read", "/home/u/.ssh/config"), None),
            (
                Kind::Search,
                ToolCall {
                    tool: "Grep".to_owned(),
                    path: Some("src".to_owned()),
                    pattern: Some(".gnupg".to_owned()),
                    ..ToolCall::default()
                },
                None,
            ),
        ];

        for (kind, call, expected) in rows {
            let verdict = evaluate(call, *kind);
            match expected {
                Some(needle) => {
                    let v = verdict.unwrap_or_else(|| panic!("expected block for {call:?}"));
                    assert_eq!(v.rule_id, RULE_ID);
                    assert_eq!(v.rule_class, RuleClass::SecurityFence);
                    assert_eq!(v.policy, GuardPolicyKind::Bypass);
                    assert!(
                        matches!(&v.decision, HookDecision::Block(msg) if msg.contains(needle)),
                        "expected Block containing {needle}, got {:?}",
                        v.decision
                    );
                }
                None => assert!(
                    verdict.is_none(),
                    "unexpected verdict for {call:?}: {verdict:?}"
                ),
            }
        }
    }
}
