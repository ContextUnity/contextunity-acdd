---
doc_type: api
title: acdd-gw CLI reference
---

# `acdd-gw` CLI reference

Local sandboxed execution gateway, secret broker, NDJSON channel supervisor, and filtered MCP proxy. See [CLI reference](cli.md) and [Local channels runbook](../runbooks/gateway-local-channels.md).

| Subcommand | Purpose |
| --- | --- |
| `acdd-gw sandbox\|guard\|exec` | Inspect kernel sandbox, scan guard diffs, or run sandboxed commands. |
| `acdd-gw secret set\|delete --service <s> --account <a>` | Store (bounded stdin `<= 64 KiB`) or delete an OS keyring secret. |
| `acdd-gw secret check [--config gw.yaml]` | Validate `gw.yaml` schema and verify every `SecretRef` resolves. |
| `acdd-gw run [--config gw.yaml] <runner> [-- args...]` | Launch a runner with `env_clear` + per-child `SecretRef` injection. |
| `acdd-gw serve [--config gw.yaml]` | Supervise NDJSON channels, dispatch `routes:` (runners or direct bridges), and run `schedules:` heartbeats. |
| `acdd-gw mcp [--config gw.yaml] --packs <p1,p2>` | Run fail-closed filtered JSON-RPC 2.0 stdio MCP proxy for selected `tool_packs`. |

`gw.yaml` enforces `deny_unknown_fields`, rejects plaintext secrets, and accepts closed `SecretRef` URIs (`keyring://svc/acct`, `systemd-cred://name`, `gopass://<prefix>/path` under `gopass_allowed_prefix`, `0600` non-symlink `file:///abs`).
