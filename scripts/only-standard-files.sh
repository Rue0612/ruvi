#!/usr/bin/env bash
# Runs a command that inherits only standard input, output and error.
#
# Usage: ./scripts/only-standard-files.sh COMMAND [ARGS...]
#
# A plugin's service refuses to start when somebody left another file open
# (docs/decisions/0071-services-start-in-their-sandboxes.md), and so do its
# tests. GitHub's runner and some terminals leave some.
set -euo pipefail

# Bash reads this script through it, and nobody inherits it.
readonly bash_own=255

for path in /proc/self/fd/*; do
  fd="${path##*/}"
  if [[ "$fd" =~ ^[0-9]+$ ]] && ((fd > 2 && fd != bash_own)); then
    exec {fd}>&-
  fi
done
exec "$@"
