#!/usr/bin/env bash
# Universal, anti-spam System 0 PreInvocation hook (prototype for Rust src/cli/hooks/):
# 1. Resolves (run, node, worker_id, role) by normalized session_id from .acdd/run/sessions.json
# 2. On CHECKPOINT (auto-compact), injects compact active gate context once per checkpoint
# 3. Delivers unread blackboard @mentions addressed to this session's worker_id (works for ANY
#    participant: builder, reviewer, architect, or coordinator) with lastSeenSeq dedup
# 4. Budget/timer guard applies ONLY to registered non-coordinator workers; hard `terminate`
#    is fenced strictly inside enforceWorktreePrefix with 1-shot anti-spam circuit breaker.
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

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CONFIG_FILE="${ACDD_GUARD_CONFIG:-${SCRIPT_DIR}/../guard-budget.json}"

DEFAULT_MODE="advisory"
ENFORCE_PREFIX=""
NOTIFY_COORD="true"
AUDIT_INTERVAL_MIN=15
WARN_MIN=30
HARD_MIN=60
WARN_INV=35
HARD_INV=60
WARN_TOK=1500000
HARD_TOK=3000000

if [[ -f "$CONFIG_FILE" ]]; then
  eval "$(jq -r '
    "DEFAULT_MODE=\(.defaultMode // "advisory" | @sh)",
    "ENFORCE_PREFIX=\(.enforceWorktreePrefix // "" | @sh)",
    "NOTIFY_COORD=\(if .notifyCoordinator == false then "false" else "true" end | @sh)",
    "AUDIT_INTERVAL_MIN=\(.auditIntervalMinutes // 15)",
    "WARN_MIN=\(.warnMinutes // 30)",
    "HARD_MIN=\(.hardMinutes // 60)",
    "WARN_INV=\(.warnInvocations // 35)",
    "HARD_INV=\(.hardInvocations // 60)",
    "WARN_TOK=\(.warnTokens // 1500000)",
    "HARD_TOK=\(.hardTokens // 3000000)"
  ' "$CONFIG_FILE" 2>/dev/null || true)"
fi

ENFORCE_PREFIX="${ACDD_GUARD_ENFORCE_WORKTREE:-$ENFORCE_PREFIX}"
NOTIFY_COORD="${ACDD_GUARD_NOTIFY_COORDINATOR:-$NOTIFY_COORD}"
AUDIT_INTERVAL_MIN="${ACDD_GUARD_AUDIT_MINUTES:-$AUDIT_INTERVAL_MIN}"
WARN_MIN="${ACDD_GUARD_WARN_MINUTES:-$WARN_MIN}"
HARD_MIN="${ACDD_GUARD_HARD_MINUTES:-$HARD_MIN}"
WARN_INV="${ACDD_GUARD_WARN_INVOCATIONS:-$WARN_INV}"
HARD_INV="${ACDD_GUARD_HARD_INVOCATIONS:-$HARD_INV}"
WARN_TOK="${ACDD_GUARD_WARN_TOKENS:-$WARN_TOK}"
HARD_TOK="${ACDD_GUARD_HARD_TOKENS:-$HARD_TOK}"

eval "$(printf '%s' "$INPUT" | jq -r '
  "SESSION_ID=\(.session_id // .conversationId // .conversation_id // .thread_id // "" | @sh)",
  "INV_NUM=\(.invocationNum // 0)",
  "INIT_STEPS=\(.initialNumSteps // 0)",
  "TRANSCRIPT=\(.transcriptPath // "" | @sh)",
  "ARTIFACT_DIR=\(.artifactDirectoryPath // "" | @sh)",
  "AGENT_CWD=\(.cwd // "" | @sh)"
' 2>/dev/null || true)"
SESSION_ID="${SESSION_ID:-${OMP_SESSION_ID:-}}"

# Resolve session binding (run, node, worker_id, role) from .acdd/run/sessions.json
RUN_REF="${ACDD_RUN:-}"
NODE_REF=""
WORKER_REF="${ACDD_WORKER:-}"
ROLE="unknown"

SESSIONS_FILE="${AGENT_CWD}/.acdd/run/sessions.json"
if [[ -n "$SESSION_ID" && -n "$AGENT_CWD" && -f "$SESSIONS_FILE" ]]; then
  eval "$(jq -r --arg sid "$SESSION_ID" '
    (.[$sid] // null) as $s |
    if $s != null then
      "RUN_REF=\($s.run // "" | @sh)",
      "NODE_REF=\($s.node // "" | @sh)",
      "WORKER_REF=\($s.worker_id // "" | @sh)",
      "ROLE=\($s.role // "unknown" | @sh)",
      (if ($s.audit_interval_minutes // null) != null then "AUDIT_INTERVAL_MIN=\($s.audit_interval_minutes)" else empty end)
    else empty end
  ' "$SESSIONS_FILE" 2>/dev/null || true)"
fi

# Fallback to active-claim.json if no explicit session binding yet
if [[ -z "$RUN_REF" && -n "$AGENT_CWD" && -f "${AGENT_CWD}/.acdd/run/active-claim.json" ]]; then
  eval "$(jq -r '
    "RUN_REF=\(.run_name // .run_id // "" | @sh)",
    "NODE_REF=\(.node_id // "" | @sh)"
  ' "${AGENT_CWD}/.acdd/run/active-claim.json" 2>/dev/null || true)"
fi

# Load per-conversation state
STATE_FILE=""
TURN_ID=0
TURN_START_EPOCH=0
TURN_START_STEP=0
PREV_CKPT=0
LAST_SEEN_SEQ=0
WARNED_TIME=0
WARNED_INV=0
WARNED_TOK=0
TERMINATED_TURN_ID=-1
LAST_TERM_EPOCH=0
LAST_BB_POLL_EPOCH=0
LAST_AUDIT_PING_EPOCH=0

if [[ -n "$ARTIFACT_DIR" ]]; then
  mkdir -p "${ARTIFACT_DIR}/scratch" 2>/dev/null || true
  STATE_FILE="${ARTIFACT_DIR}/scratch/.acdd_guard_state.json"
  if [[ -f "$STATE_FILE" ]]; then
    eval "$(jq -r '
      "TURN_ID=\(.turnId // 0)",
      "TURN_START_EPOCH=\(.turnStartEpoch // 0)",
      "TURN_START_STEP=\(.turnStartStep // 0)",
      "PREV_CKPT=\(.lastCheckpointStep // 0)",
      "LAST_SEEN_SEQ=\(.lastSeenSeq // 0)",
      "WARNED_TIME=\(.warnedTime // 0)",
      "WARNED_INV=\(.warnedInv // 0)",
      "WARNED_TOK=\(.warnedTok // 0)",
      "TERMINATED_TURN_ID=\(.terminatedTurnId // -1)",
      "LAST_TERM_EPOCH=\(.lastTerminatedEpoch // 0)",
      "LAST_BB_POLL_EPOCH=\(.lastBbPollEpoch // 0)",
      "LAST_AUDIT_PING_EPOCH=\(.lastAuditPingEpoch // 0)"
    ' "$STATE_FILE" 2>/dev/null || true)"
  fi
fi

NOW_EPOCH="$(date -u +%s)"
# Anti-spam cooldown: even across retry turns, never emit another HARD STOP within 60s
if (( LAST_TERM_EPOCH > 0 && (NOW_EPOCH - LAST_TERM_EPOCH) < 60 )); then
  printf '{}\n'
  exit 0
fi
# Start a fresh turn timer cleanly on invocationNum == 0 (never depends on USER_INPUT)
if (( INV_NUM == 0 || TURN_START_EPOCH == 0 )); then
  TURN_ID=$(( TURN_ID + 1 ))
  TURN_START_EPOCH="$NOW_EPOCH"
  TURN_START_STEP="$INIT_STEPS"
  WARNED_TIME=0
  WARNED_INV=0
  WARNED_TOK=0
fi

# Anti-spam circuit breaker: never emit more than one HARD STOP per turn
if (( TERMINATED_TURN_ID == TURN_ID )); then
  printf '{}\n'
  exit 0
fi

# Extract CHECKPOINT and per-turn tokens from transcript.jsonl
LAST_CKPT_STEP=0
TURN_TOKENS=0
if [[ -n "$TRANSCRIPT" && -f "$TRANSCRIPT" ]]; then
  eval "$(jq -sr --argjson start_step "$TURN_START_STEP" '
    (map(select(.type == "CHECKPOINT")) | last.step_index // 0) as $ckpt |
    (map(select(.type == "PLANNER_RESPONSE" and ((.step_index // 0) >= $start_step)) |
      ((.input_tokens // 0) + (.cache_read_tokens // 0) + (.output_tokens // 0))) | add // 0) as $tokens |
    "LAST_CKPT_STEP=\($ckpt)",
    "TURN_TOKENS=\($tokens)"
  ' "$TRANSCRIPT" 2>/dev/null || true)"
fi

ELAPSED_MIN=$(( (NOW_EPOCH - TURN_START_EPOCH) / 60 ))

MESSAGES=()
HARD_REASON=""

# 1. Post-compact (CHECKPOINT) gate-context auto-injection (applies to ANY agent)
if (( LAST_CKPT_STEP > PREV_CKPT )); then
  GATE_CTX=""
  if [[ -n "$RUN_REF" && -n "$NODE_REF" ]] && command -v acdd >/dev/null 2>&1; then
    GATE_CTX="$(cd "${AGENT_CWD:-.}" && timeout 2 acdd show "$NODE_REF" --run "$RUN_REF" 2>/dev/null | head -n 30 || true)"
  fi
  MSG="[ACDD Post-Compact Context] Compacted at step ${LAST_CKPT_STEP}. Re-anchor: use ACDD MCP tools first, no inline python3, heavy cargo commands with WaitMsBeforeAsync=500."
  if [[ -n "$GATE_CTX" ]]; then
    MSG="${MSG}
Active gate snapshot (run=${RUN_REF}, node=${NODE_REF}, worker=${WORKER_REF:-unknown}):
${GATE_CTX}"
  elif [[ -n "$RUN_REF" ]]; then
    MSG="${MSG} Active run=${RUN_REF}, node=${NODE_REF:-none}, worker=${WORKER_REF:-unknown}."
  fi
  MESSAGES+=("$MSG")
  PREV_CKPT="$LAST_CKPT_STEP"
fi

# 2. Universal blackboard @mention delivery for ANY registered participant (throttled >= 5s on mid-turn calls, always checked on inv=0)
if [[ -n "$RUN_REF" && -n "$WORKER_REF" ]] && command -v acdd >/dev/null 2>&1; then
  if (( INV_NUM == 0 || (NOW_EPOCH - LAST_BB_POLL_EPOCH) >= 5 )); then
    LAST_BB_POLL_EPOCH="$NOW_EPOCH"
    BB_JSON="$(cd "${AGENT_CWD:-.}" && timeout 2 acdd blackboard --action read --run "$RUN_REF" --mentions-only --recipient "$WORKER_REF" --since-seq "$LAST_SEEN_SEQ" --limit 5 --format json 2>/dev/null || true)"
    if [[ -n "$BB_JSON" ]]; then
      NEW_MAX_SEQ="$(printf '%s' "$BB_JSON" | jq -r '(.items // []) | map(.seq // 0) | max // 0' 2>/dev/null || echo 0)"
      if (( NEW_MAX_SEQ > LAST_SEEN_SEQ )); then
        DIGEST="$(printf '%s' "$BB_JSON" | jq -r '(.items // []) | map("- [#\(.id) \(.topic) from \(.author)]: \(.payload[0:400])") | join("\n")' 2>/dev/null || true)"
        if [[ -n "$DIGEST" ]]; then
          MESSAGES+=("[ACDD Blackboard @${WORKER_REF}] New directives:
${DIGEST}")
        fi
        LAST_SEEN_SEQ="$NEW_MAX_SEQ"
      fi
    fi
  fi
fi

# 3. Budget/timer guard ONLY for claimed non-coordinator workers (never kills coordinator/interactive)
IN_TEST_WT=0
if [[ -n "$ENFORCE_PREFIX" && -n "$AGENT_CWD" ]]; then
  if [[ "$AGENT_CWD" == "$ENFORCE_PREFIX" || "$AGENT_CWD" == "${ENFORCE_PREFIX}/"* ]]; then
    IN_TEST_WT=1
  fi
fi

MODE="$DEFAULT_MODE"
if (( IN_TEST_WT == 1 )); then
  MODE="${ACDD_GUARD_MODE:-enforce}"
else
  MODE="${ACDD_GUARD_MODE:-$DEFAULT_MODE}"
  [[ "$MODE" == "enforce" ]] && MODE="advisory"
fi

if [[ "$MODE" != "off" && "$ROLE" == "worker" ]]; then
  if [[ "$MODE" == "enforce" && "$IN_TEST_WT" -eq 1 ]]; then
    if (( HARD_MIN > 0 && ELAPSED_MIN >= HARD_MIN )); then
      HARD_REASON="Worker active turn elapsed (${ELAPSED_MIN}m) reached hard budget (${HARD_MIN}m)."
    elif (( HARD_INV > 0 && INV_NUM >= HARD_INV )); then
      HARD_REASON="Worker turn invocations (${INV_NUM}) reached hard budget (${HARD_INV})."
    elif (( HARD_TOK > 0 && TURN_TOKENS >= HARD_TOK )); then
      HARD_REASON="Worker turn tokens (${TURN_TOKENS}) reached hard budget (${HARD_TOK})."
    fi
  fi

  if [[ -z "$HARD_REASON" ]]; then
    # Configurable periodic architect audit trigger (default 15m, overridable per session in sessions.json or guard-budget.json)
    if (( AUDIT_INTERVAL_MIN > 0 && ELAPSED_MIN >= AUDIT_INTERVAL_MIN )); then
      AUDIT_DUE_SEC=$(( AUDIT_INTERVAL_MIN * 60 ))
      if (( LAST_AUDIT_PING_EPOCH == 0 || (NOW_EPOCH - LAST_AUDIT_PING_EPOCH) >= AUDIT_DUE_SEC )); then
        LAST_AUDIT_PING_EPOCH="$NOW_EPOCH"
        if [[ "$NOTIFY_COORD" == "true" || "$NOTIFY_COORD" == "1" ]] && [[ -n "$RUN_REF" ]] && command -v acdd >/dev/null 2>&1; then
          AUDIT_PAYLOAD="@agent:coordinator [ACDD Audit Pulse] worker=${WORKER_REF:-unknown} node=${NODE_REF:-unknown} elapsed=${ELAPSED_MIN}m (interval=${AUDIT_INTERVAL_MIN}m) inv=${INV_NUM} tokens=${TURN_TOKENS} — consider spawning architect review to post @${WORKER_REF:-worker} steer or @agent:coordinator restart directive."
          ( cd "${AGENT_CWD:-.}" && timeout 3 acdd blackboard --action post --run "$RUN_REF" --topic notes --author "${WORKER_REF:-acdd-guard}" ${NODE_REF:+--node "$NODE_REF"} --payload "$AUDIT_PAYLOAD" >/dev/null 2>&1 ) &
        fi
      fi
    fi

    if (( WARN_MIN > 0 && ELAPSED_MIN >= WARN_MIN && WARNED_TIME == 0 )); then
      MESSAGES+=("[ACDD Budget Guard] Active turn elapsed ${ELAPSED_MIN}m (soft ${WARN_MIN}m). Checkpoint, verify, or escalate.")
      WARNED_TIME=1
    fi
    if (( WARN_INV > 0 && INV_NUM >= WARN_INV && WARNED_INV == 0 )); then
      MESSAGES+=("[ACDD Budget Guard] Turn invocations reached ${INV_NUM} (soft ${WARN_INV}). Wrap up or escalate.")
      WARNED_INV=1
    fi
    if (( WARN_TOK > 0 && TURN_TOKENS >= WARN_TOK && WARNED_TOK == 0 )); then
      MESSAGES+=("[ACDD Budget Guard] Turn tokens reached ${TURN_TOKENS} (soft ${WARN_TOK}). Avoid context bloat.")
      WARNED_TOK=1
    fi
  fi
fi

if [[ -n "$HARD_REASON" ]]; then
  TERMINATED_TURN_ID="$TURN_ID"
  LAST_TERM_EPOCH="$NOW_EPOCH"
fi

# Persist state atomically
if [[ -n "$STATE_FILE" ]]; then
  TMP_STATE="${STATE_FILE}.tmp.$$"
  jq -n \
    --argjson tid "$TURN_ID" \
    --argjson tse "$TURN_START_EPOCH" \
    --argjson tss "$TURN_START_STEP" \
    --argjson ckpt "$PREV_CKPT" \
    --argjson seq "$LAST_SEEN_SEQ" \
    --argjson wt "$WARNED_TIME" \
    --argjson wi "$WARNED_INV" \
    --argjson wk "$WARNED_TOK" \
    --argjson term "$TERMINATED_TURN_ID" \
    --argjson lte "$LAST_TERM_EPOCH" \
    --argjson lbp "$LAST_BB_POLL_EPOCH" \
    --argjson lap "$LAST_AUDIT_PING_EPOCH" \
    '{turnId: $tid, turnStartEpoch: $tse, turnStartStep: $tss, lastCheckpointStep: $ckpt, lastSeenSeq: $seq, warnedTime: $wt, warnedInv: $wi, warnedTok: $wk, terminatedTurnId: $term, lastTerminatedEpoch: $lte, lastBbPollEpoch: $lbp, lastAuditPingEpoch: $lap}' \
    > "$TMP_STATE" 2>/dev/null && mv "$TMP_STATE" "$STATE_FILE" 2>/dev/null || rm -f "$TMP_STATE"
fi

if [[ -n "$HARD_REASON" ]]; then
  jq -n --arg msg "[ACDD Budget Guard — HARD STOP] ${HARD_REASON} Save/inspect the worktree and restart in a fresh clean-room context." '{
    injectSteps: [{ errorMessage: { userMessage: $msg } }],
    terminationBehavior: "terminate"
  }'
  exit 0
fi

if (( ${#MESSAGES[@]} > 0 )); then
  COMBINED="$(printf '%s\n' "${MESSAGES[@]}")"
  jq -n --arg msg "$COMBINED" '{
    injectSteps: [{ systemMessage: { systemMessage: $msg } }],
    terminationBehavior: ""
  }'
  exit 0
fi

printf '{}\n'
