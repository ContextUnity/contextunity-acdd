#!/usr/bin/env bash
set -euo pipefail

# Read-only, layout-preserving live-corpus verification harness.
# Exports pinned commits via `git archive` into a scoped temp directory,
# verifies build/score/lint/overview/docs check against manifest rules, and
# enforces BEFORE == AFTER temp cleanup for contextunity-test-* and acdd-*.

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/.." && pwd)"
manifest_path="${script_dir}/live-corpus/manifest.json"
acdd_bin="${ACDD_BIN:-}"
milestone="CODE-001"
only_repo=""
dry_run=0

usage() {
    cat <<'EOF'
Usage: scripts/verify-live-corpus.sh [options]
  --milestone <ID>   Milestone tag to verify (default: CODE-001)
  --manifest <PATH>  Pin manifest JSON (default: scripts/live-corpus/manifest.json)
  --bin <PATH>       Path to acdd binary (default: ./target/release/acdd or PATH)
  --only <NAME>      Verify a single repo by manifest name (dependencies still export)
  --dry-run          Validate manifest and report repo availability without running acdd
  --help             Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --milestone) milestone="${2:?missing value for --milestone}"; shift 2 ;;
        --manifest) manifest_path="${2:?missing value for --manifest}"; shift 2 ;;
        --bin) acdd_bin="${2:?missing value for --bin}"; shift 2 ;;
        --only) only_repo="${2:?missing value for --only}"; shift 2 ;;
        --dry-run) dry_run=1; shift ;;
        --help|-h) usage; exit 0 ;;
        *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
    esac
done

command -v jq >/dev/null 2>&1 || { echo "error: jq is required" >&2; exit 2; }
[ -f "$manifest_path" ] || { echo "error: manifest not found: $manifest_path" >&2; exit 2; }
manifest_dir="$(cd "$(dirname "$manifest_path")" && pwd)"
manifest_milestone="$(jq -er '.milestone' "$manifest_path" 2>/dev/null || true)"
if [ "$manifest_milestone" != "$milestone" ]; then
    echo "error: manifest milestone '${manifest_milestone}' does not match --milestone '${milestone}'" >&2
    exit 2
fi

if [ -z "$acdd_bin" ]; then
    if [ -x "${repo_root}/target/release/acdd" ]; then
        acdd_bin="${repo_root}/target/release/acdd"
    elif [ -x "${repo_root}/target/debug/acdd" ]; then
        acdd_bin="${repo_root}/target/debug/acdd"
    else
        acdd_bin="$(command -v acdd || true)"
    fi
fi
[ "$dry_run" -eq 1 ] || [ -x "$acdd_bin" ] || { echo "error: acdd binary not found/executable: '$acdd_bin'" >&2; exit 2; }
acdd_code_bin=""
if [ "$dry_run" -eq 0 ]; then
    acdd_bin_dir="$(cd "$(dirname "$acdd_bin")" && pwd)"
    if [ -x "${acdd_bin_dir}/acdd-code" ]; then
        acdd_code_bin="${acdd_bin_dir}/acdd-code"
    else
        echo "error: sibling acdd-code binary not found/executable next to '${acdd_bin}' (expected '${acdd_bin_dir}/acdd-code')" >&2
        exit 2
    fi
fi

is_uint() { [[ "${1:-}" =~ ^[0-9]+$ ]]; }
is_num() { [[ "${1:-}" =~ ^[0-9]+([.][0-9]+)?$ ]]; }

count_tmp_leaks_in_dir() {
    local dir="${1%/}"
    if [ -z "$dir" ] || [ ! -d "$dir" ]; then
        printf '0\n'
        return 0
    fi
    local matches=()
    shopt -s nullglob
    matches=("$dir"/contextunity-test-* "$dir"/acdd-*)
    shopt -u nullglob
    printf '%s\n' "${#matches[@]}"
}

run_tmp=""
cleanup() {
    local rc=$?
    trap - EXIT INT TERM
    if [ -n "$run_tmp" ] && [ -d "$run_tmp" ]; then
        rm -rf "$run_tmp" 2>/dev/null || true
    fi
    return "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

base_tmp="${TMPDIR:-/tmp}"
base_tmp="${base_tmp%/}"
[ -n "$base_tmp" ] || base_tmp="/tmp"
before_tmp="$(count_tmp_leaks_in_dir "$base_tmp")"
run_tmp="$(mktemp -d "${base_tmp}/acdd-live-corpus.XXXXXX")"

export TMPDIR="${run_tmp}/tmp"
mkdir -p "$TMPDIR"

resolve_repo_path() {
    local name="$1" default_path="$2" self_check="$3"
    local env_key="ACDD_CORPUS_$(printf '%s' "$name" | tr '[:lower:]-' '[:upper:]_')"
    local override="${!env_key:-}"
    local chosen=""
    if [ -n "$override" ]; then
        chosen="$override"
    elif [ "$self_check" = "true" ]; then
        chosen="$repo_root"
    else
        chosen="$default_path"
    fi
    case "$chosen" in
        "~/"*) chosen="${HOME}/${chosen:2}" ;;
        '$HOME/'*) chosen="${HOME}/${chosen:6}" ;;
    esac
    printf '%s\n' "$chosen"
}

export_commit() {
    local src="$1" commit="$2" dest="$3"
    mkdir -p "$dest"
    git -C "$src" archive "$commit" | tar -x -C "$dest"
}

echo "Live corpus verification: milestone=${milestone} bin=${acdd_bin:-none} code_bin=${acdd_code_bin:-none} dry_run=${dry_run}"

repo_count="$(jq -r '.repos | length' "$manifest_path")"
failures=0
passed=0
not_run=0

# First pass: export all available repos into layout-preserving paths so linked_workspaces resolve.
declare -a repo_names=() repo_exported=()
for ((i=0; i<repo_count; i++)); do
    name="$(jq -r ".repos[$i].name" "$manifest_path")"
    layout_rel="$(jq -r ".repos[$i].layout_rel" "$manifest_path")"
    default_path="$(jq -r ".repos[$i].default_path" "$manifest_path")"
    commit="$(jq -r ".repos[$i].commit" "$manifest_path")"
    self_check="$(jq -r ".repos[$i].self_check // false" "$manifest_path")"
    src_path="$(resolve_repo_path "$name" "$default_path" "$self_check")"
    repo_names+=("$name")

    if [ ! -d "${src_path}/.git" ] && [ ! -f "${src_path}/.git" ]; then
        repo_exported+=("missing")
        if [ "$self_check" = "true" ]; then
            echo "  [$name] self_check repo missing .git at path=${src_path}" >&2
            failures=$((failures + 1))
        fi
        continue
    fi
    if ! git -C "$src_path" cat-file -e "${commit}^{commit}" 2>/dev/null; then
        echo "  [$name] commit_missing commit=${commit} path=${src_path}" >&2
        repo_exported+=("missing_commit")
        [ "$self_check" = "true" ] && failures=$((failures + 1))
        continue
    fi
    if [ "$dry_run" -eq 1 ]; then
        repo_exported+=("available")
        continue
    fi
    dest="${run_tmp}/ws/${layout_rel}"
    export_commit "$src_path" "$commit" "$dest"
    while IFS= read -r extra; do
        [ -n "$extra" ] && export_commit "$src_path" "$commit" "${run_tmp}/ws/${extra}"
    done < <(jq -r ".repos[$i].archive_also[]?" "$manifest_path")
    repo_exported+=("exported")
done

# Second pass: verify each requested repo against its manifest rules.
matched_only=0
for ((i=0; i<repo_count; i++)); do
    name="${repo_names[$i]}"
    state="${repo_exported[$i]}"
    if [ -n "$only_repo" ]; then
        [ "$name" != "$only_repo" ] && continue
        matched_only=1
    fi
    if [ "$state" != "exported" ] && [ "$state" != "available" ]; then
        echo "RESULT repo=${name} status=not_run reason=${state}"
        not_run=$((not_run + 1))
        continue
    fi
    if [ "$dry_run" -eq 1 ]; then
        echo "RESULT repo=${name} status=available"
        passed=$((passed + 1))
        continue
    fi

    layout_rel="$(jq -r ".repos[$i].layout_rel" "$manifest_path")"
    ws="${run_tmp}/ws/${layout_rel}"
    config_mode="$(jq -r ".repos[$i].config_mode" "$manifest_path")"
    docs_cfg_rel="$(jq -r ".repos[$i].docs_check_config // empty" "$manifest_path")"
    run_docs_check="$(jq -r ".repos[$i].run_docs_check // false" "$manifest_path")"
    require_zero="$(jq -r ".repos[$i].rules.require_zero_findings // false" "$manifest_path")"
    allow_partial="$(jq -r ".repos[$i].rules.allow_partial_rules // false" "$manifest_path")"
    max_errors="$(jq -r ".repos[$i].rules.max_errors // \"none\"" "$manifest_path")"
    max_warnings="$(jq -r ".repos[$i].rules.max_warnings // \"none\"" "$manifest_path")"
    min_score="$(jq -r ".repos[$i].rules.min_score // \"none\"" "$manifest_path")"
    max_cold_ms="$(jq -r ".repos[$i].rules.max_cold_build_ms // empty" "$manifest_path")"
    max_noop_ms="$(jq -r ".repos[$i].rules.max_warm_noop_ms // empty" "$manifest_path")"
    max_pub_ms="$(jq -r ".repos[$i].rules.max_publish_ms // empty" "$manifest_path")"
    docs_must_pass="$(jq -r ".repos[$i].rules.docs_check_must_pass // false" "$manifest_path")"

    build_json="${run_tmp}/out/${name}.build.json"
    noop_json="${run_tmp}/out/${name}.noop.json"
    score_json="${run_tmp}/out/${name}.score.json"
    lint_json="${run_tmp}/out/${name}.lint.json"
    overview_json="${run_tmp}/out/${name}.overview.json"
    docs_out="${run_tmp}/out/${name}.docs.txt"
    mkdir -p "${run_tmp}/out"

    cfg_args=()
    copied_emb_cfg=""
    if [ "$config_mode" = "embedded" ]; then
        emb="$(jq -r ".repos[$i].embedded_config" "$manifest_path")"
        copied_emb_cfg="${ws}/.acdd.embedded.yaml"
        cp "${manifest_dir}/${emb}" "$copied_emb_cfg"
        cfg_args=(--config ".acdd.embedded.yaml")
    fi

    build_rc=0
    "$acdd_bin" -C "$ws" "${cfg_args[@]}" --format json build >"$build_json" 2>"${build_json}.err" || build_rc=$?
    noop_rc=0
    "$acdd_bin" -C "$ws" "${cfg_args[@]}" --format json build >"$noop_json" 2>"${noop_json}.err" || noop_rc=$?
    score_rc=0
    "$acdd_bin" -C "$ws" "${cfg_args[@]}" --format json score >"$score_json" 2>"${score_json}.err" || score_rc=$?
    lint_rc=0
    "$acdd_bin" -C "$ws" "${cfg_args[@]}" --format json lint --categories all --limit 100 >"$lint_json" 2>"${lint_json}.err" || lint_rc=$?

    docs_rc="skip"
    if [ "$run_docs_check" = "true" ]; then
        d_args=("${cfg_args[@]}")
        copied_docs_cfg=""
        if [ -n "$docs_cfg_rel" ]; then
            copied_docs_cfg="${ws}/.acdd.docs-check.yaml"
            cp "${manifest_dir}/${docs_cfg_rel}" "$copied_docs_cfg"
            d_args=(--config ".acdd.docs-check.yaml")
        fi
        docs_rc=0
        "$acdd_bin" -C "$ws" "${d_args[@]}" docs check >"$docs_out" 2>&1 || docs_rc=$?
        [ -n "$copied_docs_cfg" ] && rm -f "$copied_docs_cfg"
    fi

    files="$(jq -er 'if (.files | type=="number" and .>=0 and floor==.) then .files else empty end' "$build_json" 2>/dev/null || echo "?")"
    nodes="$(jq -er 'if (.nodes | type=="number" and .>=0 and floor==.) then .nodes else empty end' "$build_json" 2>/dev/null || echo "?")"
    edges="$(jq -er 'if (.edges | type=="number" and .>=0 and floor==.) then .edges else empty end' "$build_json" 2>/dev/null || echo "?")"
    doc_sections="$(jq -er 'if (.doc_sections | type=="number" and .>=0 and floor==.) then .doc_sections else empty end' "$build_json" 2>/dev/null || echo "?")"
    build_mode="$(jq -er 'if (.build_mode | type=="string") then .build_mode else empty end' "$build_json" 2>/dev/null || echo "?")"
    output_root="$(jq -er 'if (.output_root | type=="string" and length>0) then .output_root else empty end' "$build_json" 2>/dev/null || echo "")"
    elapsed_ms="$(jq -er 'if (.elapsed_ms | type=="number" and .>=0) then .elapsed_ms else empty end' "$build_json" 2>/dev/null || echo "?")"
    publish_ms="$(jq -er 'if (.publish_ms | type=="number" and .>=0) then .publish_ms else empty end' "$build_json" 2>/dev/null || echo "?")"
    link_wait_ms="$(jq -er 'if (.link_wait_ms == null) then 0 elif (.link_wait_ms | type=="number" and .>=0) then .link_wait_ms else empty end' "$build_json" 2>/dev/null || echo "?")"
    noop_mode="$(jq -er 'if (.build_mode | type=="string") then .build_mode else empty end' "$noop_json" 2>/dev/null || echo "?")"
    noop_root="$(jq -er 'if (.output_root | type=="string" and length>0) then .output_root else empty end' "$noop_json" 2>/dev/null || echo "")"
    noop_files="$(jq -er 'if (.files | type=="number" and .>=0 and floor==.) then .files else empty end' "$noop_json" 2>/dev/null || echo "?")"
    noop_nodes="$(jq -er 'if (.nodes | type=="number" and .>=0 and floor==.) then .nodes else empty end' "$noop_json" 2>/dev/null || echo "?")"
    noop_edges="$(jq -er 'if (.edges | type=="number" and .>=0 and floor==.) then .edges else empty end' "$noop_json" 2>/dev/null || echo "?")"
    noop_docs="$(jq -er 'if (.doc_sections | type=="number" and .>=0 and floor==.) then .doc_sections else empty end' "$noop_json" 2>/dev/null || echo "?")"
    noop_elapsed_ms="$(jq -er 'if (.elapsed_ms | type=="number" and .>=0) then .elapsed_ms else empty end' "$noop_json" 2>/dev/null || echo "?")"
    score_val="$(jq -er '.overall_score // .score // empty' "$score_json" 2>/dev/null || echo "?")"
    errors="$(jq -er '.counts.error // .summary.errors // empty' "$lint_json" 2>/dev/null || echo "?")"
    warnings="$(jq -er '.counts.warn // .summary.warnings // empty' "$lint_json" 2>/dev/null || echo "?")"
    partial_n="$(jq -er 'if type=="object" then ((.partial_rules // []) | length) else empty end' "$lint_json" 2>/dev/null || echo "?")"

    reasons=()
    [ "$build_rc" -ne 0 ] && reasons+=("build_rc=${build_rc}")
    [ "$noop_rc" -ne 0 ] && reasons+=("noop_rc=${noop_rc}")
    [ "$score_rc" -ne 0 ] && reasons+=("score_rc=${score_rc}")
    [ "$lint_rc" -gt 1 ] && reasons+=("lint_rc=${lint_rc}")
    [ "$build_mode" != "cold" ] && reasons+=("cold_mode=${build_mode}")
    if ! is_uint "$files" || ! is_uint "$nodes" || ! is_uint "$edges" || ! is_uint "$doc_sections" || [ -z "$output_root" ]; then
        reasons+=("invalid_build_json(f=${files},n=${nodes},e=${edges},d=${doc_sections})")
    fi
    if ! is_num "$elapsed_ms" || ! is_num "$publish_ms" || ! is_num "$link_wait_ms" \
        || ! jq -e 'def nn: type=="number" and .>=0; (.persistence | type=="object" and ([.bulk_paths_ms,.persist_files_ms,.fts_insert_ms,.doc_fts_insert_ms,.persist_graph_ms,.indexes_ms,.seal_ms,.seal_projection_ms,.seal_fts_ms,.seal_snapshot_ms,.seal_snapshot_logical_domains_ms,.seal_snapshot_install_ms,.encode_facts_ms,.restore_payload_ms] | all(nn))) and (.linker | type=="object" and ([.index_ms,.value_flow_ms,.resolve_ms,.merge_ms,.total_ms] | all(nn)))' "$build_json" >/dev/null 2>&1; then
        reasons+=("incomplete_build_telemetry(elapsed=${elapsed_ms},pub=${publish_ms},link_wait=${link_wait_ms})")
    fi
    if ! jq -e ".repos[$i].rules | ([.max_cold_build_ms,.max_warm_noop_ms,.max_publish_ms] | all(type==\"number\" and .>0))" "$manifest_path" >/dev/null 2>&1; then
        reasons+=("missing_perf_budgets(cold=${max_cold_ms},noop=${max_noop_ms},pub=${max_pub_ms})")
    else
        is_num "$elapsed_ms" && awk -v v="$elapsed_ms" -v b="$max_cold_ms" 'BEGIN{exit !(v+0 > b+0)}' && reasons+=("cold_ms=${elapsed_ms}>${max_cold_ms}")
        is_num "$publish_ms" && awk -v v="$publish_ms" -v b="$max_pub_ms" 'BEGIN{exit !(v+0 > b+0)}' && reasons+=("publish_ms=${publish_ms}>${max_pub_ms}")
    fi
    [ "$noop_mode" != "up_to_date" ] && reasons+=("noop_mode=${noop_mode}")
    if [ -z "$noop_root" ] || [ "$noop_root" != "$output_root" ] \
        || ! is_uint "$noop_files" || ! is_uint "$noop_nodes" || ! is_uint "$noop_edges" || ! is_uint "$noop_docs" \
        || [ "$noop_files" != "$files" ] || [ "$noop_nodes" != "$nodes" ] || [ "$noop_edges" != "$edges" ] || [ "$noop_docs" != "$doc_sections" ]; then
        reasons+=("noop_telemetry_mismatch(f=${noop_files},n=${noop_nodes},e=${noop_edges},d=${noop_docs})")
    fi
    if ! is_num "$noop_elapsed_ms"; then
        reasons+=("invalid_noop_elapsed=${noop_elapsed_ms}")
    elif is_num "$max_noop_ms" && awk -v v="$noop_elapsed_ms" -v b="$max_noop_ms" 'BEGIN{exit !(v+0 > b+0)}'; then
        reasons+=("warm_noop_ms=${noop_elapsed_ms}>${max_noop_ms}")
    fi
    orphan_overlays=0
    if [ -d "${ws}/.acdd/overlays" ]; then
        orphan_overlays="$(find "${ws}/.acdd/overlays" -mindepth 1 -maxdepth 1 | wc -l | tr -d ' ')"
    fi
    [ "$orphan_overlays" -ne 0 ] && reasons+=("orphan_overlays=${orphan_overlays}")
    if ! is_num "$score_val"; then
        reasons+=("invalid_score_json(s=${score_val})")
    elif [ "$min_score" != "none" ] && awk -v s="$score_val" -v m="$min_score" 'BEGIN{exit !(s+0 < m+0)}'; then
        reasons+=("score=${score_val}<${min_score}")
    fi
    if ! is_uint "$errors" || ! is_uint "$warnings" || ! is_uint "$partial_n"; then
        reasons+=("invalid_lint_json(e=${errors},w=${warnings},p=${partial_n})")
    else
        [ "$allow_partial" = "false" ] && [ "$partial_n" -gt 0 ] && reasons+=("partial_rules=${partial_n}")
        while IFS= read -r fpr; do
            [ -z "$fpr" ] && continue
            if jq -e --arg r "$fpr" 'any(.partial_rules[]?; .rule_id == $r)' "$lint_json" >/dev/null 2>&1; then
                reasons+=("forbidden_partial=${fpr}")
            fi
        done < <(jq -r ".repos[$i].rules.forbidden_partial_rules[]?" "$manifest_path")
        if [ "$require_zero" = "true" ] && { [ "$errors" -ne 0 ] || [ "$warnings" -ne 0 ]; }; then
            reasons+=("expected_zero_findings(e=${errors},w=${warnings})")
        fi
        [ "$max_errors" != "none" ] && [ "$errors" -gt "$max_errors" ] && reasons+=("errors=${errors}>${max_errors}")
        [ "$max_warnings" != "none" ] && [ "$warnings" -gt "$max_warnings" ] && reasons+=("warnings=${warnings}>${max_warnings}")
        while IFS= read -r rd; do
            [ -z "$rd" ] && continue
            if ! jq -e --arg d "$rd" 'any((.items // .findings // [])[]; .rule_id == $d or ((.rule_id // "") + ":" + (.path // "")) == $d)' "$lint_json" >/dev/null 2>&1; then
                rd_rule="${rd%%:*}"
                rd_json="${run_tmp}/out/${name}.rd.json"
                rd_rc=0
                "$acdd_bin" -C "$ws" "${cfg_args[@]}" --format json lint --rule "$rd_rule" --limit 100 >"$rd_json" 2>/dev/null || rd_rc=$?
                if [ "$rd_rc" -gt 1 ] || ! jq -e --arg d "$rd" 'any((.items // .findings // [])[]; .rule_id == $d or ((.rule_id // "") + ":" + (.path // "")) == $d)' "$rd_json" >/dev/null 2>&1; then
                    reasons+=("missing_retained_defect=${rd}")
                fi
            fi
        done < <(jq -r ".repos[$i].rules.retained_defects[]?" "$manifest_path")
    fi

    if jq -e "(.repos[$i].rules.expected_skipped_files // []) | length > 0" "$manifest_path" >/dev/null 2>&1; then
        overview_rc=0
        "$acdd_bin" -C "$ws" "${cfg_args[@]}" --format json query overview >"$overview_json" 2>"${overview_json}.err" || overview_rc=$?
        if [ "$overview_rc" -ne 0 ]; then
            reasons+=("overview_rc=${overview_rc}")
        else
            while IFS= read -r sf; do
                [ -z "$sf" ] && continue
                if ! jq -e --arg f "$sf" 'any(.skipped_files.largest[]?; .path == $f or (.path | endswith("/" + $f)))' "$overview_json" >/dev/null 2>&1; then
                    reasons+=("missing_skipped_file=${sf}")
                fi
            done < <(jq -r ".repos[$i].rules.expected_skipped_files[]?" "$manifest_path")
        fi
    fi

    [ "$docs_must_pass" = "true" ] && [ "$docs_rc" != "0" ] && reasons+=("docs_rc=${docs_rc}")
    [ -n "$copied_emb_cfg" ] && rm -f "$copied_emb_cfg"

    if [ "${#reasons[@]}" -gt 0 ]; then
        echo "RESULT repo=${name} status=fail files=${files} nodes=${nodes} elapsed_ms=${elapsed_ms} publish_ms=${publish_ms} noop_ms=${noop_elapsed_ms} link_wait_ms=${link_wait_ms} score=${score_val} errors=${errors} warnings=${warnings} partial=${partial_n} docs_rc=${docs_rc} reasons=$(IFS=,; echo "${reasons[*]}")"
        [ "$partial_n" != "0" ] && [ "$partial_n" != "?" ] && echo "  partial_rules: $(jq -c '.partial_rules' "$lint_json" 2>/dev/null || true)"
        [ "$docs_must_pass" = "true" ] && [ "$docs_rc" != "0" ] && echo "  docs_check: $(head -n 5 "$docs_out" 2>/dev/null | tr '\n' ' ' || true)"
        failures=$((failures + 1))
    else
        echo "RESULT repo=${name} status=pass files=${files} nodes=${nodes} elapsed_ms=${elapsed_ms} publish_ms=${publish_ms} noop_ms=${noop_elapsed_ms} link_wait_ms=${link_wait_ms} score=${score_val} errors=${errors} warnings=${warnings} partial=${partial_n} docs_rc=${docs_rc}"
        passed=$((passed + 1))
    fi
done

if [ -n "$only_repo" ] && [ "$matched_only" -eq 0 ]; then
    echo "error: --only repo '${only_repo}' not found in manifest" >&2
    exit 2
fi

# Check run_tmp/tmp sub-directory for leaked acdd-* / contextunity-test-* entries before cleanup.
after_inner="$(count_tmp_leaks_in_dir "$TMPDIR")"
rm -rf "$run_tmp"
run_tmp=""
after_tmp="$(count_tmp_leaks_in_dir "$base_tmp")"

echo "Summary: passed=${passed} failed=${failures} not_run=${not_run} base_tmp_before=${before_tmp} base_tmp_after=${after_tmp} inner_tmp_after=${after_inner}"
if [ "$after_inner" -ne 0 ]; then
    echo "error: leaked temp entries in isolated TMPDIR (${after_inner})" >&2
    exit 1
fi
if [ "$after_tmp" -ne "$before_tmp" ]; then
    echo "error: leaked temp entries in ${base_tmp} (${before_tmp} -> ${after_tmp})" >&2
    exit 1
fi
if [ "$failures" -ne 0 ]; then
    exit 1
fi
