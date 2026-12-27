#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

if [[ ! -e themes/contextunity/theme.toml ]]; then
  theme="${CU_THEME_ROOT:-../../contextunity-theme/templates/zola}"
  if [[ ! -e "$theme/theme.toml" && -z "${CU_THEME_ROOT:-}" && -e "../../../../contextunity-theme/templates/zola/theme.toml" ]]; then
    theme="../../../../contextunity-theme/templates/zola"
  fi
  if [[ ! -e "$theme/theme.toml" ]]; then
    echo "Shared theme not found at $theme. Clone ContextUnity/contextunity-theme or set CU_THEME_ROOT." >&2
    exit 1
  fi
  mkdir -p themes
  ln -sfn "$(realpath "$theme")" themes/contextunity
fi

python3 sync-docs.py

case "${1:-build}" in
  serve|--serve)
    shift || true
    zola serve "$@"
    ;;
  check|--check)
    shift || true
    zola build "$@"
    zola check --skip-external-links
    ;;
  build|--build)
    if [[ "${1:-}" == "build" || "${1:-}" == "--build" ]]; then
      shift || true
    fi
    zola build "$@"
    ;;
  *)
    zola build "$@"
    ;;
esac
