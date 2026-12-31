---
doc_type: guide
title: Local channels and workflow gateway runbook
---

# Local channels and workflow gateway runbook

Deploy `acdd-gw serve` with standalone NDJSON stdio (`v: 1`) channel binaries (`channel-telegram`, `channel-signal` from `contextunity-channels`), isolated `SecretRef` injection, filtered `acdd-gw mcp --packs`, direct channel-to-channel bridging, `schedules:` heartbeats, and `systemd --user`. See [`acdd-gw` CLI reference](../reference/cli-acdd-gw.md).

## 1. Secrets (`keyring://`, `gopass://`, `systemd-cred://`, `0600` `file://`)

Store secrets outside the repository; `gw.yaml` only accepts symbolic `SecretRef` handles:

```bash
# OS Keyring (GNOME Keyring / KWallet / macOS Keychain):
printf '%s' "$TG_BOT_TOKEN" | acdd-gw secret set --service acdd --account tg-bot

# Or gopass subfolder inside your synced store (or dedicated mount):
gopass insert agents/telegram/bot-token
gopass insert agents/signal/account
gopass insert agents/traverse/adminlegacy_cookie
```

Set `gopass_allowed_prefix: agents` in `gw.yaml`; any `gopass://` lookup outside `agents/` fails closed. Agent processes never receive channel or upstream credentials, and `acdd hook pre-tool` (`RuleClass::SecurityFence`) blocks direct agent calls to `gopass`, `secret-tool`, `gpg`, and secret-store paths across all harnesses including `lean-ctx`.

## 2. Signal Setup (`signal-cli-native-bin`, no JVM/Docker)

1. Install native `signal-cli` (`signal-cli-native-bin` on Arch/Omarchy — ~25 MB RAM, no JVM).
2. Link as a Linked Device (scan **inside Signal -> Settings -> Linked Devices -> Link New Device**, keeping the command open until linked):
   ```bash
   stdbuf -oL signal-cli link -n "acdd-gw" | while IFS= read -r uri; do
     printf '%s' "$uri" | qrencode -s 10 -m 4 -o /tmp/signal-qr.png
     xdg-open /tmp/signal-qr.png &
   done
   ```
3. Verify with `signal-cli listAccounts` and remove `/tmp/signal-qr.png`.
4. `channel-signal` supports direct messages, **Note to Self** (`syncMessage.sentMessage`), and **Signal groups** (`chat_id: "group:<base64_group_id>"`).

## 3. Telegram Setup (Private Chat & Forum Topics Control Plane)

- `channel-telegram` runs autonomous long-polling (`getUpdates` + `sendMessage`), renders `buttons` as `InlineKeyboardMarkup`, and converts `callback_query` presses into standard inbound commands.
- For multi-workflow isolation, create a private supergroup with **Topics (Tabs layout)** enabled and promote the bot with **Manage Topics** — each workflow/run gets its own topic (`createForumTopic`) without mixing chat history.
- To steer an open `agy` coordinator session from a route runner, invoke `agy -r <conversation_id> -p "<message>"` (plus `acdd blackboard --action post` for audit).

## 4. Example `gw.yaml`

```yaml
gopass_allowed_prefix: agents
channels:
  telegram:
    command: channel-telegram
    secrets: { TG_BOT_TOKEN: "gopass://agents/telegram/bot-token" }
    allowed_senders: ["100000001 (@operator)"]
    allowed_chats: ["100000001", "-1001234567890"]
  signal:
    command: channel-signal
    secrets: { SIGNAL_ACCOUNT: "gopass://agents/signal/account" }
    allowed_senders: ["+380XXXXXXXXX"]
    allowed_chats: ["+380XXXXXXXXX", "group:<base64_group_id>"]

mcp_upstreams:
  erp: { command: erp-mcp-server, args: ["stdio"], secrets: { ERP_COOKIE: "gopass://agents/traverse/adminlegacy_cookie" } }
tool_packs:
  erp_orders: { upstream: erp, tools: ["get_order", "list_orders", "update_tracking"] }

runners:
  triage: { command: /usr/local/bin/acdd-triage, secrets: { API_KEY: "keyring://acdd/llm" }, tool_packs: ["erp_orders"] }
  keepalive: { command: /usr/local/bin/check-cookie, secrets: { COOKIE: "gopass://agents/traverse/adminlegacy_cookie" } }

routes:
  - { channel: telegram, match_prefix: "/triage", runner: triage, tool_packs: ["erp_orders"] }
  - { channel: telegram, match_prefix: "/sig ", forward_channel: signal, forward_chat_id: "+380XXXXXXXXX" }
  - { channel: signal, match_prefix: "/tg ", forward_channel: telegram, forward_chat_id: "100000001" }

schedules:
  session_keepalive:
    runner: keepalive
    every_secs: 600
    timeout_secs: 30
    on_failure: { channel: telegram, chat_id: "100000001" }
```

## 5. Validate, Filtered MCP Packs, and `systemd --user`

Verify all `SecretRef` entries before startup:

```bash
acdd-gw secret check --config ~/.config/acdd-gw/gw.yaml
```

Runners receive `ACDD_GW_PACKS` + runner-only secrets and connect agents to `acdd-gw mcp --config ~/.config/acdd-gw/gw.yaml --packs "${ACDD_GW_PACKS}"` (fail-closed 5–10 tool view). Install `~/.config/systemd/user/acdd-gw.service` and enable with `systemctl --user daemon-reload && systemctl --user enable --now acdd-gw.service`:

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
