---
doc_type: guide
title: Local channels and workflow gateway runbook
---

# Local channels and workflow gateway runbook

Deploy `acdd-gw serve` with NDJSON stdio adapters (`channel-telegram`, `channel-signal` + `signal-cli-native-bin`), isolated secrets, filtered `acdd-gw mcp --packs`, direct bridging, `schedules:` heartbeats, and `systemd --user`. See [`acdd-gw` CLI reference](../reference/cli-acdd-gw.md).

## 1. Secrets (`keyring://` and isolated `gopass://` `agents/` mount)

```bash
printf '%s' "$TG_BOT_TOKEN" | acdd-gw secret set --service acdd --account tg-bot
gopass mounts add agents ~/.local/share/gopass/stores/agents && gopass insert agents/telegram/bot-token
```
Set `gopass_allowed_prefix: agents`; paths outside `agents/` fail closed. Never store plaintext tokens, cookies, or phone numbers in `gw.yaml`.

## 2. Example `gw.yaml`

```yaml
gopass_allowed_prefix: agents
channels:
  telegram: { command: channel-telegram, args: ["--poll"], secrets: { TELEGRAM_BOT_TOKEN: "gopass://agents/telegram/bot-token" }, allowed_senders: ["100000001"], allowed_chats: ["100000001"] }
  signal: { command: channel-signal, args: ["--signal-cli", "signal-cli-native-bin", "--account", "<E164_ACCOUNT>"], secrets: { SIGNAL_LINK_PIN: "keyring://acdd/signal-pin" }, allowed_senders: ["<E164_OPERATOR>"], allowed_chats: ["<E164_OPERATOR>"] }
mcp_upstreams: { github: { command: github-mcp-server, args: ["stdio"], secrets: { GITHUB_TOKEN: "keyring://acdd/gh-ro" } } }
tool_packs: { gh_read: { upstream: github, tools: ["list_issues", "get_pull_request"] } }
runners:
  triage: { command: /usr/local/bin/acdd-triage, secrets: { API_KEY: "keyring://acdd/llm" }, tool_packs: ["gh_read"] }
  keepalive: { command: /usr/local/bin/check-cookie, secrets: { COOKIE: "gopass://agents/keepalive/cookie" } }
routes:
  - { channel: telegram, match_prefix: "/triage", runner: triage, tool_packs: ["gh_read"] }
  - { channel: telegram, match_prefix: "/sig", forward_channel: signal, forward_chat_id: "<E164_OPERATOR>" }
  - { channel: signal, match_prefix: "/tg", forward_channel: telegram, forward_chat_id: "100000001" }
schedules: { session_keepalive: { runner: keepalive, every_secs: 900, timeout_secs: 30, on_failure: { channel: telegram, chat_id: "100000001" } } }
```

## 3. Validate, MCP packs, and `systemd --user`

Run `acdd-gw secret check --config ~/.config/acdd-gw/gw.yaml` before startup. Runners receive `ACDD_GW_PACKS` + runner-only secrets and invoke `acdd-gw mcp --config ~/.config/acdd-gw/gw.yaml --packs "${ACDD_GW_PACKS}"`. Install `~/.config/systemd/user/acdd-gw.service` (`systemctl --user daemon-reload && systemctl --user enable --now acdd-gw.service`):
```ini
[Unit]
Description=ACDD local channel supervisor and workflow gateway
After=network-online.target
[Service]
Type=simple
ExecStart=%h/.local/bin/acdd-gw serve --config %h/.config/acdd-gw/gw.yaml
Restart=on-failure
RestartSec=3
TimeoutStopSec=15
NoNewPrivileges=yes
PrivateTmp=yes
[Install]
WantedBy=default.target
```
