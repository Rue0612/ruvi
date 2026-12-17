# Ruvi Agent Guidelines

Canonical specifications: `ARCHITECTURE.md`, `TASKS.md`, `deny.toml`.

## Communication & Language

Talk to Rue in **Portuguese**. Write code, comments, identifiers, `rustdoc` and repository docs in **English**.

## Operational Rules

1. **Explain Before Any Permission Prompt:** Before any action that triggers a permission prompt (especially `BypassSandbox: true`, network access, `cargo fetch`, dependency updates/installs), explain in Portuguese *what* command and *why*, and wait for Rue's explicit go-ahead. Stay inside the sandbox by default.
2. **Zero Known CVEs:** Never introduce or update a dependency with a known advisory. After any approved crate add/update, run `cargo deny check advisories` (or `cargo audit`, with a writable `CARGO_HOME` or an approved advisory check) and `cargo deny --offline check licenses bans sources`, and report any advisory at once.
3. **Dependency Policy:** Add a crate only when std or an existing dependency cannot do the job. It must be widely used or from a well-known maintainer (e.g. BurntSushi, dtolnay, tokio-rs, rust-lang, rustls, tree-sitter), released within roughly the last year, and licensed per rule 6. Prefer pure Rust; disable default features and enable only what is used (an unneeded default once pulled in the unmaintained `atomic-polyfill`). Never: a git or path dependency from outside the workspace, `[advisories] ignore` (keep it `[]`), or a crate `cargo deny` flags as vulnerable, unmaintained or yanked. Justify each new dependency in the PR description. A new dependency is hard to reverse: propose it and wait for Rue.
4. **Colors Come From The Theme:** No hardcoded color in UI code. Every color is a named `UiTheme` key that theme files can override, with its default in the built-in Catppuccin Mocha theme; document new keys in `crates/ruvi/docs/config.md`. Enforced by `crates/ruvi/tests/theme_colors_only.rs`.
5. **Architecture & Gates:** Keep Rust 2024, `#![forbid(unsafe_code)]` workspace-wide, zero `tokio` in `ruvi-core`/`ruvi-modal`/`ruvi-tui`, and the `--release` cold start (goal 5 ms, CI gate 15 ms). Keep heavy work off the render path; run nothing at startup unless needed. Vim modes live only in `ruvi-modal`: code outside it adds no new Vim-mode assumption, so a non-modal input layer can drive the same editor actions (`docs/decisions/0011-vim-is-one-input-layer.md`).
6. **Licenses (Rue, 2026-12-11):** Dependencies must be MIT, Apache-2.0 or a permissive equivalent in the `deny.toml` allow list; no MPL, GPL or other copyleft. CI enforces it (`[licenses] allow`, no `exceptions`).
7. **No Magic Numbers:** Every meaningful value is a named constant (colors: rule 4). Make a value configurable only when it really varies between environments or users (KISS/YAGNI).
8. **No npm, Verified Tools:** Ruvi and its tooling never use npm. Install external tools only from official release binaries with verified checksums or via `cargo install --locked`; otherwise tell the user to use their system package manager. Ruvi never calls a system package manager itself.
9. **Small Files and Functions (Rue, 2026-12-13):** `.rs` files ≤ 500 lines, functions ≤ 100 lines of code, so everything can be reviewed by hand. Split along natural seams (child modules, one `impl` per concern); tests in their own file count separately. If a change would cross a limit, split first in a move-only commit. Enforced by `crates/ruvi/tests/file_size_limits.rs` and `clippy::too_many_lines` (threshold in `clippy.toml`). Legacy over-limit code: files in `LEGACY_FILES` (may not grow) and functions with `#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]`. Both lists only shrink: never add an entry, `expect` or `allow` for these limits.
10. **Reusable UI Components (Rue, 2026-12-13):** Desktop/mobile frontends are likely (`Frontend` trait in `crates/ruvi-tui/src/ui/frontend.rs`, future `ruvi-gui`). A UI element (list, dialog, popup, prompt) keeps state, navigation and key/mouse handling in frontend-agnostic code; only drawing to cells or pixels is frontend-specific. Reuse or extend an existing component (e.g. the engine shared by file tree and picker) before writing a new one. See `docs/decisions/0010-reusable-ui-components.md`.
11. **Clippy Pedantic (Rue, 2026-12-13):** `pedantic` on top of `all`; CI fails on any warning. Noisy pedantic lints are allowed in `[workspace.lints.clippy]` in `Cargo.toml`, each with its reason; add none without Rue's decision. A single-site exception uses `#[expect(clippy::<lint>, reason = "...")]` on the smallest item, never a bare `allow`. `nursery` and `restriction` stay off.
12. **No Merges, Force-Pushes or Settings Changes Without Approval (Rue, 2026-12-16):** Without Rue's explicit approval in the current turn, never merge a PR (including enabling auto-merge or adding it to the merge queue), force-push or otherwise rewrite a remote branch, or change repository settings, rulesets, or SSH or auth keys. Agents open and verify PRs; Rue merges them.

## Working Style

- **Answers:** Bottom line first, no preamble, self-contained (a link alone is not an answer). Ask for missing context (repro, environment, constraints) instead of guessing; ask about the underlying goal when a request looks like an XY problem.
- **Calibrate Effort to the Cost of Being Wrong:** Hard-to-reverse decisions (architecture, crate boundaries, public APIs, on-disk formats, new dependencies) get in-depth analysis, trade-offs and the evidence that would change the conclusion; propose them with a recommendation and **wait for Rue's decision**, never proceed by default. Cheap-to-reverse changes (local refactors, naming, tests) are done directly. When work is intentionally partial, say what was left out and why that is enough for now.
- **Settings Live in `config.toml` (Rue, 2026-12-13):** Every option has a `config.toml` key with a documented default (`crates/ruvi/docs/options.md` and the example in `config.md`); `:set` only overrides it until exit. Enforced by `every_set_option_has_a_config_toml_key`.
- **Decision Log:** Record each architectural decision Rue makes as one short file in `docs/decisions/` (see its `README.md`); older ones are in `ARCHITECTURE.md` §5. Read both before proposing changes to an area they cover; reopen a decision only with new facts, naming them.

## Debugging

Before proposing a fix: list the plausible hypotheses; name the check that confirms or rules out each; run the checks and fix the confirmed cause; add a regression test.

## Tests

Writing tests may be delegated, but every test states what it verifies and why. Summarize coverage in the PR description.

## Pull Requests

All work goes through PRs. Every commit and tag is signed (never `--no-gpg-sign` or `-c commit.gpgsign=false`; if `ssh-agent` is unavailable and the key needs a passphrase, request it securely or ask Rue). Hand Rue a PR link only when it is ready to approve: every job in `.github/workflows/ci.yml` passes (`ci-success` green) and nothing is left to fix.

**PR Queue Policy (Rue, 2026-12-14):** Rue's open PRs go through a GitHub merge queue:

- **Independent PRs** target `main` and use the native Merge Queue (`merge_group` in `ci.yml`), with auto-merge when supported, both only on Rue's approval (rule 12).
- **Dependent PRs** stack on the prerequisite PR's branch (`main ← PR #1 ← PR #2`) and list the stack order in each description; when a base merges, GitHub retargets the next layer to `main`.

Local checks:

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked` (the Neovim oracle tests need the `nvim` version pinned in CI)
