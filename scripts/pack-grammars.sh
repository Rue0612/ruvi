#!/bin/sh
# Compiles and packs every grammar of the catalog for this platform
# (decision 0083). `ruvi-grammars` publishes the result.
#
# Usage: ./scripts/pack-grammars.sh OUT URL
#   OUT  a new directory for the archives and `prebuilt.toml`
#   URL  where the archives will be published
#
# The same commits and compiler always give the same bytes, so anybody can
# build them again and compare.

set -eu

if [ "$#" -ne 2 ]; then
  echo "usage: $0 OUT URL" >&2
  exit 2
fi
cd "$(dirname "$0")/.."

cargo build --locked -p ruvi-core --features treesitter --example pack_grammars
# `assert` writes the source's path, a temporary one, into the parser.
CFLAGS='-Wno-builtin-macro-redefined -D__FILE__="grammar"' \
  "${CARGO_TARGET_DIR:-target}/debug/examples/pack_grammars" "$1" "$2"
