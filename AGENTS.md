# Ruvi Agent Guidelines

Read `ARCHITECTURE.md` and `docs/decisions/` before changing an area. Code cites these rule numbers: never renumber them.

## Rules

1. **Permission first.** Explain and wait for approval before leaving the sandbox, using the network or installing anything. The only exceptions are fetching locked dependencies and pushing your own branch.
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

- Security comes first. For any other design decision that is hard to reverse, recommend an option and wait. When it is cheap to reverse, take your recommendation and say so. Ask one question at a time.
- Record decisions in `docs/decisions/`. Open pull requests take numbers too: look at them before you take the next one.
- Fix bugs by testing hypotheses, and add a regression test. No workarounds: fix the cause where it lives. If only a workaround is possible, say so and ask first.
- Say what a change does to a security rule, looser or stricter, before anybody merges it.
- Anything that saves what the user did is off by default and expires.
- Everything in the repository is in English.
- Show a screenshot of every UI change before opening its PR, and include those screenshots in the PR description. Screenshots in a PR, captions included, are always in English.
- When a change on screen is hard to judge from still pictures, such as an animation, record a short GIF or video for the PR, whichever costs fewer tokens. Otherwise screenshots are enough.
- Keymaps read as English sentences. Keep `:help` current.
- Unknown keys do nothing: keys that are no command never run or type their leftovers (decision 0106).
- A PR that changes a screen updates its page in `docs/screens/` and the pictures that changed (`docs/screens/README.md`).
- Explain every PR that changes code, so that it reads as steps in Ruvi: put a `ruvi-review` block in its description, as `:help pull-request-explanations` says. After each push, bring it up to date, its `commit` too. A change that nobody explained still shows, as `Not explained`.
- Sign every commit. Hand over a PR only when CI is green.

## Checks

- `./scripts/check.sh --fast`: formatting, 500-line file-size limit, and strict Clippy (including `ruvi-plugin-sdk --all-features`). `.githooks/pre-commit` runs the same; its header says how to install a copy.
- `./scripts/check.sh`: everything CI runs on Linux, including the `tokio` feature of `ruvi-plugin-sdk`. In default `--strict` mode it exports `RUVI_REQUIRE_ALL_TESTS=1` and requires Rust 1.90, `cargo-deny`, the pinned Neovim oracle, and on Linux `bwrap` (`bubblewrap` >= 0.12, installable via `./scripts/install-bubblewrap.sh`) with unprivileged user namespace access (probed via `bwrap --unshare-all --ro-bind / / true`; on Ubuntu 24.04+, enable with `sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0`). It also sets `RUVI_TEST_GRAMMAR_CACHE` to `target/test-grammars` (overridable via the environment) so repeat local runs of `catalog_grammars_color_real_code` work offline once warmed. Pass `--allow-missing-tools` to warn and exit 0 when optional local prerequisites (or GitHub access on a cold grammar cache) are unavailable.
- `cargo test -p ruvi-core --test all --locked -- <file>::`: one integration test file of `ruvi-core`, `ruvi-modal` or `ruvi-tui`. A new file there needs its `mod` in `tests/all.rs` (decision 0152).
- `cargo test -p ruvi-plugin-sdk --all-features --locked`: run all `ruvi-plugin-sdk` unit tests (default and `tokio`) directly.
- Only Linux is checked and released for now (decision 0080). The Windows job in `ci.yml`, the macOS one in `macos.yml` (strict Clippy, `-D warnings`) and both platforms in `release.yml` run only by hand. Locally on macOS, run `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo clippy -p ruvi-plugin-sdk --all-targets --all-features --locked -- -D warnings`.
- A test that needs what a sandbox may refuse (a terminal, another sandbox, a socket) asks `needs::available` or `needs::require_all` first (`crates/test-support/needs.rs`). It then skips with a reason there, and fails in CI or strict `./scripts/check.sh` runs (`RUVI_REQUIRE_ALL_TESTS=1`).
