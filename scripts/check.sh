#!/bin/sh
# Local CI parity check runner for Ruvi.
# Mirrors all local-capable jobs from .github/workflows/ci.yml.
#
# Usage:
#   ./scripts/check.sh                       Run full CI parity checks (strict mode)
#   ./scripts/check.sh --fast                Run fast checks (fmt, file-size, clippy)
#   ./scripts/check.sh --full                Run full CI parity checks (default)
#   ./scripts/check.sh --strict              Exit non-zero if optional tools are missing (default)
#   ./scripts/check.sh --allow-missing-tools Warn instead of failing when optional tools are missing

set -eu

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

mode="full"
strict=1
missing_tools=""

usage() {
  cat <<'EOF'
Usage: ./scripts/check.sh [OPTIONS]

Options:
  --fast                 Run fast checks only (fmt, 500-line file-size, clippy)
  --full                 Run all local-capable CI checks (default)
  --strict               Fail if optional tools (nvim, bwrap, Rust MSRV, cargo-deny) are missing (default)
  --allow-missing-tools  Warn and continue when optional tools are missing
  -h, --help             Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --fast|fast)
      mode="fast"
      ;;
    --full|full)
      mode="full"
      ;;
    --strict)
      strict=1
      ;;
    --allow-missing-tools)
      strict=0
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'error: unknown argument: %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

step() {
  printf '\n==> %s\n' "$1"
}

record_missing_tool() {
  if [ -z "$missing_tools" ]; then
    missing_tools="$1"
  else
    missing_tools="$missing_tools, $1"
  fi
}

note_missing_tool() {
  tool_name="$1"
  install_hint="$2"
  printf 'warning: %s is not installed.\n' "$tool_name" >&2
  printf '  Install hint: %s\n' "$install_hint" >&2
  record_missing_tool "$tool_name"
}

check_bwrap() {
  if [ "$(uname -s)" != "Linux" ]; then
    return 0
  fi
  if ! command -v bwrap >/dev/null 2>&1; then
    note_missing_tool \
      "bwrap" \
      "Install bubblewrap >= 0.12 (for example via ./scripts/install-bubblewrap.sh PREFIX); without it sandbox tests are skipped"
  elif ! bwrap --unshare-all --ro-bind / / true >/dev/null 2>&1; then
    printf 'warning: bwrap cannot create unprivileged user namespaces; sandbox tests will be skipped.\n' >&2
    printf '  Hint: on Ubuntu 24.04+, run: sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0\n' >&2
    printf '  Service sandboxes also require bubblewrap >= 0.12 (see ./scripts/install-bubblewrap.sh).\n' >&2
    record_missing_tool "bwrap (unprivileged user namespaces)"
  fi
}

step "Rustfmt"
cargo fmt --all --check

step "File size limits (AGENTS.md rule 9)"
cargo test --quiet --locked -p ruvi --test file_size_limits

step "Clippy"
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p ruvi-plugin-sdk --all-targets --all-features --locked -- -D warnings
cargo clippy -p ruvi-core -p ruvi-modal -p ruvi-protocols -p ruvi-tui --locked -- -D warnings

if [ "$mode" = "fast" ]; then
  printf '\nFast checks passed.\n'
  exit 0
fi

step "Rustdoc"
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
RUSTDOCFLAGS="-D warnings" cargo doc -p ruvi-plugin-sdk --no-deps --all-features --locked

# The version the oracle's expected values follow; ci.yml is the source.
nvim_version="$(sed -n 's/^  NVIM_VERSION: *"\(.*\)"/\1/p' .github/workflows/ci.yml)"

step "Workspace tests (with the Neovim $nvim_version oracle when installed)"
# Without bubblewrap and unprivileged user namespaces, sandbox tests skip
# themselves unless RUVI_REQUIRE_ALL_TESTS=1 is set.
check_bwrap
if [ "$strict" -eq 1 ]; then
  export RUVI_REQUIRE_ALL_TESTS=1
fi
if nvim --version 2>/dev/null | head -n 1 | grep -qxF "NVIM v$nvim_version"; then
  RUVI_VIM_ORACLE=1 ./scripts/only-standard-files.sh cargo test --workspace --locked
else
  note_missing_tool \
    "nvim $nvim_version" \
    "Download it from https://github.com/neovim/neovim/releases/tag/v$nvim_version and add it to PATH"
  printf 'Running workspace tests without the Neovim oracle...\n'
  ./scripts/only-standard-files.sh cargo test --workspace --locked
fi

step "Colors of real code (uses RUVI_TEST_GRAMMAR_CACHE)"
grammar_cache="${RUVI_TEST_GRAMMAR_CACHE:-$repo_root/target/test-grammars}"
if [ "$strict" -eq 1 ]; then
  RUVI_TEST_GRAMMAR_CACHE="$grammar_cache" \
    cargo test -p ruvi-core --features treesitter --lib --locked catalog_grammars_color_real_code -- --ignored
else
  grammar_log="$(mktemp)"
  if RUVI_TEST_GRAMMAR_CACHE="$grammar_cache" \
    cargo test -p ruvi-core --features treesitter --lib --locked catalog_grammars_color_real_code -- --ignored \
    >"$grammar_log" 2>&1; then
    cat "$grammar_log"
    rm -f "$grammar_log"
  else
    status=$?
    cat "$grammar_log"
    if grep -q 'git failed for https://github.com/' "$grammar_log"; then
      printf 'warning: could not reach GitHub to populate %s; skipping catalog grammar highlight test.\n' "$grammar_cache" >&2
      printf '  Hint: run once with network access to warm %s; repeat runs work offline.\n' "$grammar_cache" >&2
      record_missing_tool "GitHub access (grammar cache)"
      rm -f "$grammar_log"
    else
      rm -f "$grammar_log"
      exit "$status"
    fi
  fi
fi

step "ruvi-plugin-sdk tests (--all-features)"
cargo test -p ruvi-plugin-sdk --all-features --locked

step "MSRV check"
msrv="$(sed -n 's/^rust-version *= *"\(.*\)"/\1/p' Cargo.toml)"
if [ -z "$msrv" ]; then
  printf 'error: could not read rust-version from Cargo.toml\n' >&2
  exit 1
fi
if command -v rustup >/dev/null 2>&1 && rustup run "$msrv" rustc --version >/dev/null 2>&1; then
  RUSTUP_TOOLCHAIN="$msrv" cargo check --workspace --locked
  RUSTUP_TOOLCHAIN="$msrv" cargo check -p ruvi-plugin-sdk --all-features --locked
else
  note_missing_tool \
    "Rust $msrv" \
    "rustup toolchain install $msrv --profile minimal --no-self-update"
fi

step "cargo-deny"
if cargo deny --version >/dev/null 2>&1; then
  cargo deny --locked check licenses bans sources
  cargo deny --locked check advisories
else
  note_missing_tool \
    "cargo-deny" \
    "cargo install --locked cargo-deny"
fi

step "Release build, smoke test, and cold-start gate (< 15 ms)"
cargo build --release --locked
./target/release/ruvi --version
./target/release/ruvi --help
RUVI_REQUIRE_COLD_START=1 cargo test --release --locked -p ruvi --test cold_start -- --nocapture --test-threads=1

if [ -n "$missing_tools" ]; then
  if [ "$strict" -eq 1 ]; then
    printf '\nerror: strict mode failed because optional CI tools are missing: %s\n' "$missing_tools" >&2
    printf 'Install the missing tools above, or re-run with --allow-missing-tools for partial local checks.\n' >&2
    exit 1
  fi
  printf '\nCompleted with warnings (missing optional tools: %s).\n' "$missing_tools" >&2
  exit 0
fi

printf '\nAll CI parity checks passed.\n'
