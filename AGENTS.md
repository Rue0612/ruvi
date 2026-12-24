# Ruvi Agent Guidelines

Read `ARCHITECTURE.md` and `docs/decisions/` before changing an area. Code cites these rule numbers: never renumber them.

## Rules

1. **Permission first.** Explain and wait for approval before leaving the sandbox, using the network or installing anything.
2. **No known CVEs.** Run `cargo deny check` after every dependency change.
3. **Dependencies are a last resort.** Get approval first. Only well-known, maintained crates, never from git.
4. **Colors come from the theme.**
5. **Safe and fast.** No `unsafe`, no `tokio` in the core, modal and TUI crates, cold start under 15 ms. Vim modes live only in `ruvi-modal`.
6. **Permissive licenses only,** as listed in `deny.toml`.
7. **Clean code,** KISS and YAGNI. Every option has a `config.toml` key.
8. **No npm.** Use verified official binaries or `cargo install --locked`. Ruvi never calls a system package manager.
9. **Small files and functions.** Up to 500 and 100 lines. Never add to the legacy lists.
10. **Reusable UI.** Only drawing is frontend-specific.
11. **Clippy pedantic, zero warnings.** Never use a bare `allow`.
12. **Never merge, force-push or change repository settings** without explicit approval.

## Workflow

- Security comes first. For any other design decision, recommend an option and wait. Ask one question at a time.
- Record decisions in `docs/decisions/`.
- Fix bugs by testing hypotheses, and add a regression test.
- Show a screenshot of every UI change before opening its PR. Screenshots in a PR, captions included, are always in English.
- Keymaps read as English sentences. Keep `:help` current.
- Sign every commit. Hand over a PR only when CI is green.

## Checks

Human developers can opt in to local pre-commit checks (formatting, 500-line file-size limit, and strict Clippy) with:

```sh
git config core.hooksPath .githooks
```

Run `./scripts/check.sh --fast` for routine checks, or `./scripts/check.sh` for full CI parity (use `--allow-missing-tools` if `nvim`, Rust 1.89, or `cargo-deny` is not installed locally).

Individual CI gates:

- `cargo fmt --all --check`
- `cargo test --locked -p ruvi --test file_size_limits` (500-line Rust file-size limit, honoring legacy caps)
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`
- `RUVI_VIM_ORACLE=1 cargo test --workspace --locked` (requires Neovim; omit `RUVI_VIM_ORACLE=1` to run non-oracle tests)
- `RUSTUP_TOOLCHAIN=1.89 cargo check --workspace --locked` (MSRV from `Cargo.toml`)
- `cargo deny --locked check licenses bans sources` and `cargo deny --locked check advisories`
- `cargo build --release --locked`, `./target/release/ruvi --version`, and `./target/release/ruvi --help`
- `RUVI_REQUIRE_COLD_START=1 cargo test --release --locked -p ruvi --test cold_start -- --nocapture --test-threads=1` (15 ms cold-start gate)
