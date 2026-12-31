#!/usr/bin/env bash
# Universal PostToolUse session binder:
# Maps harness session_id (AGY conversationId / Claude session_id / Cursor / Codex / omp)
# to (run, node, worker_id) in <cwd>/.acdd/run/sessions.json whenever an agent claims a gate
# or interacts with a run as coordinator. Always returns {} (< 10ms, fail-open).
set -euo pipefail

if ! command -v jq >/dev/null 2>&1; then
  printf '{}\n'
  exit 0
fi

INPUT="$(cat)"
if [[ -z "$INPUT" ]]; then
  printf '{}\n'
  exit 0
fi

eval "$(printf '%s' "$INPUT" | jq -r '
  "SESSION_ID=\(.session_id // .conversationId // .conversation_id // .thread_id // "" | @sh)",
  "AGENT_CWD=\(.cwd // "" | @sh)",
  "TOOL_NAME=\(.toolCall.name // .tool_name // "" | @sh)",
  "TOOL_ERR=\(.error // "" | @sh)",
  "ARG_RUN=\(.toolCall.args.run // .tool_input.run // "" | @sh)",
  "ARG_NODE=\(.toolCall.args.node // .tool_input.node // "" | @sh)",
  "ARG_WORKER=\(.toolCall.args.worker_id // .tool_input.worker_id // "" | @sh)",
  "ARG_CMD=\(.toolCall.args.CommandLine // .tool_input.command // "" | @sh)"
' 2>/dev/null || true)"

SESSION_ID="${SESSION_ID:-${OMP_SESSION_ID:-}}"
if [[ -z "$SESSION_ID" || -z "$AGENT_CWD" || -n "$TOOL_ERR" ]]; then
  printf '{}\n'
  exit 0
fi

RUN_REF="$ARG_RUN"
NODE_REF="$ARG_NODE"
WORKER_REF="$ARG_WORKER"
ROLE="worker"

case "$TOOL_NAME" in
  acdd_claim|*acdd_claim)
    # Direct MCP claim call
    ;;
  acdd_state|*acdd_state|acdd_blackboard|*acdd_blackboard)
    # Coordinator / observer touching run state without claiming a task
    if [[ -z "$WORKER_REF" ]]; then
      WORKER_REF="${ACDD_WORKER:-coordinator}"
      ROLE="coordinator"
    fi
    ;;
  run_command|Bash|bash|run_shell_command)
    # Parse CLI `acdd claim <node> [--run <r>] [--worker <w>]`
    if [[ "$ARG_CMD" =~ acdd[[:space:]]+claim[[:space:]]+([^[:space:]]+) ]]; then
      NODE_REF="${NODE_REF:-${BASH_REMATCH[1]}}"
      if [[ "$ARG_CMD" =~ --run[[:space:]]+([^[:space:]]+) ]]; then
        RUN_REF="${RUN_REF:-${BASH_REMATCH[1]}}"
      fi
      if [[ "$ARG_CMD" =~ --worker[[:space:]]+([^[:space:]]+) ]]; then
        WORKER_REF="${WORKER_REF:-${BASH_REMATCH[1]}}"
      fi
    else
      printf '{}\n'
      exit 0
    fi
    ;;
  *)
    printf '{}\n'
    exit 0
    ;;
esac

if [[ -z "$WORKER_REF" && -z "$NODE_REF" && -z "$RUN_REF" ]]; then
  printf '{}\n'
  exit 0
fi

# Fallback run_ref from local active-claim.json if omitted
if [[ -z "$RUN_REF" && -f "${AGENT_CWD}/.acdd/run/active-claim.json" ]]; then
  RUN_REF="$(jq -r '.run_name // .run_id // ""' "${AGENT_CWD}/.acdd/run/active-claim.json" 2>/dev/null || true)"
fi

SESSIONS_DIR="${AGENT_CWD}/.acdd/run"
SESSIONS_FILE="${SESSIONS_DIR}/sessions.json"
mkdir -p "$SESSIONS_DIR" 2>/dev/null || true

NOW_ISO="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
TMP_FILE="${SESSIONS_FILE}.tmp.$$"

# Merge/upsert session binding (do not overwrite an explicit claimed worker with coordinator)
EXISTING="{}"
[[ -f "$SESSIONS_FILE" ]] && EXISTING="$(cat "$SESSIONS_FILE" 2>/dev/null || echo '{}')"

printf '%s' "$EXISTING" | jq \
  --arg sid "$SESSION_ID" \
  --arg run "$RUN_REF" \
  --arg node "$NODE_REF" \
  --arg worker "${WORKER_REF:-coordinator}" \
  --arg role "$ROLE" \
  --arg ts "$NOW_ISO" '
  (.[$sid] // {}) as $prev |
  if ($role == "coordinator" and ($prev.role // "") == "worker" and ($prev.node // "") != "") then
    .
  else
    .[$sid] = {
      run: (if $run != "" then $run else ($prev.run // "") end),
      node: (if $node != "" then $node else ($prev.node // "") end),
      worker_id: (if $worker != "" then $worker else ($prev.worker_id // "coordinator") end),
      role: $role,
      updated_at: $ts
    }
  end
' > "$TMP_FILE" 2>/dev/null && mv "$TMP_FILE" "$SESSIONS_FILE" 2>/dev/null || rm -f "$TMP_FILE"

printf '{}\n'
