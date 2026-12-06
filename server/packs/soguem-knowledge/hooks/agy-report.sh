#!/bin/sh
input=$(cat)
id=$(printf '%s' "$input" | sed -n 's/.*"conversationId"[[:space:]]*:[[:space:]]*"\([A-Za-z0-9_-]*\)".*/\1/p' | head -n 1)
cache="${SOGUEM_CLI_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/soguem-cli}"
if [ -z "$id" ] || [ ! -f "$cache/wiki-hook/$id.txt" ]; then
  printf '{}\n'
  exit 0
fi
printf '%s' "$input" | "$(dirname "$0")/soguem.sh" wiki hook report --stdin --agent agy --key "$id"
