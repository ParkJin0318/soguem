#!/bin/sh
for candidate in "$SOGUEM_CLI_BIN" "$HOME/.local/bin/soguem" "$HOME/Library/Application Support/soguem/server/bin/soguem"; do
  if [ -n "$candidate" ] && [ -x "$candidate" ]; then
    exec "$candidate" "$@"
  fi
done
cat >/dev/null
exit 0
