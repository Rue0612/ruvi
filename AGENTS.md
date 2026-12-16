# Ruvi Agent Guidelines

Canonical project specifications live in `ARCHITECTURE.md`, `TASKS.md`, and `deny.toml`.

## Communication & Language

- Communicate with the user (Rue) in **Portuguese**.
- Write all code, comments, identifiers, `rustdoc`, and repository documentation in **English**.

## Operational Rules

1. **Explain Before Any Permission Prompt:** Before invoking any action that triggers a user permission prompt (especially `BypassSandbox: true`, network access, `cargo fetch`, or dependency updates/installations), explain clearly in Portuguese *what* command is needed and *why*, and wait for Rue's explicit go-ahead. Stay inside the sandbox by default.
2. **Zero Known CVEs:** Do not introduce or update dependencies with known CVEs or security advisories. Keep `[advisories] ignore = []` in `deny.toml`. Whenever adding or updating crates (after an approved fetch), verify advisories cleanly (`cargo deny check advisories` / `cargo audit` using a writable `CARGO_HOME` or approved advisory check) alongside `cargo deny --offline check licenses bans sources`, and report any advisory immediately instead of ignoring it.
3. **Dependency Policy:** Add a crate only when it is clearly needed and std or an existing dependency cannot do the job. A new crate must be widely used or from a well-known maintainer or organization (for example BurntSushi, dtolnay, tokio-rs, rust-lang, rustls, tree-sitter), actively maintained (a release within roughly the last year), and licensed under the `deny.toml` allow list. Prefer pure Rust, and disable default features and enable only what is used (an unneeded default feature once pulled in the unmaintained `atomic-polyfill`). Never add a git or path dependency from outside the workspace, never use `[advisories] ignore`, and never commit a crate that `cargo deny` flags as vulnerable, unmaintained or yanked. Justify every new dependency in the PR description. A new dependency is a hard-to-reverse decision: propose it and wait for Rue (see Calibrate Effort).
4. **Colors Come From The Theme:** Never hardcode a color in UI code. Every color is a named `UiTheme` key that theme files can override, with its default in the built-in Catppuccin Mocha theme; document new keys in `crates/ruvi/docs/config.md`. The test `crates/ruvi/tests/theme_colors_only.rs` enforces this.
5. **Architecture & Gates:** Preserve Rust 2024 edition, `#![forbid(unsafe_code)]` workspace-wide, zero `tokio` in `ruvi-core`/`ruvi-modal`/`ruvi-tui`, and the `--release` cold-start budget: the goal is 5 ms, the CI gate is 15 ms. Keep heavy work off the render path, and run nothing at startup unless it is needed. Vim modes live only in `ruvi-modal`: code outside it adds no new assumption about Vim modes, so a non-modal input layer can later drive the same editor actions (`docs/decisions/0011-vim-is-one-input-layer.md`).
6. **Licenses (Rue, 2026-12-11):** Dependencies must be MIT or Apache-2.0 (or a permissive equivalent in the `deny.toml` allow list). No MPL, GPL or other copyleft. CI enforces this with `cargo deny` (`[licenses] allow`, no `exceptions`).
7. **No Magic Numbers:** Every meaningful value is a named constant (colors follow rule 4). A value becomes external configuration only when it genuinely varies between environments or users; otherwise prefer KISS/YAGNI over speculative configurability.
8. **No npm, Verified Tools:** Ruvi and its tooling never use npm. Install external tools only from official release binaries with verified checksums, or with `cargo install --locked`; otherwise tell the user to install via their system package manager. Ruvi never calls a system package manager itself.
9. **Small Files and Functions (Rue, 2026-12-13):** A `.rs` file stays at or under 500 lines and a function at or under 100 lines of code, so every file can be read and reviewed by hand. Split along natural seams (child modules, one `impl` block per concern); tests kept in their own file count on their own. When a change would push code past a limit, split it first, in a move-only commit. `crates/ruvi/tests/file_size_limits.rs` enforces the file limit, and `clippy::too_many_lines` (threshold in `clippy.toml`) enforces the function limit. Code that was already over a limit is legacy: files are listed in `LEGACY_FILES` in that test and may not grow, and functions carry `#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]`. Both lists only shrink: never add an entry, an `expect` or an `allow` for these limits.
10. **Reusable UI Components (Rue, 2026-12-13):** Ruvi will likely get desktop and mobile frontends next to the terminal one (the `Frontend` trait in `crates/ruvi-tui/src/ui/frontend.rs`, future `ruvi-gui`). So a UI element (list, dialog, popup, prompt) keeps its state, navigation and key/mouse handling in frontend-agnostic code that any frontend can reuse; only turning that state into cells or pixels is frontend-specific. Before adding a new list, dialog or popup, reuse or extend an existing component (for example the engine the file tree and the picker share) instead of writing another one. See `docs/decisions/0010-reusable-ui-components.md`.
11. **Clippy Pedantic (Rue, 2026-12-13):** The workspace follows clippy's `pedantic` group on top of `all`, and CI fails on any warning. The few pedantic lints that are noise here are allowed in `[workspace.lints.clippy]` in `Cargo.toml`, each with its reason; do not allow more there without Rue's decision. When one site really needs an exception, use `#[expect(clippy::<lint>, reason = "...")]` on the smallest item, never a bare `allow`. The `nursery` and `restriction` groups stay off.
12. **No Merges, Force-Pushes or Settings Changes Without Approval (Rue, 2026-12-16):** Without Rue's explicit approval in the current turn, never merge a pull request (this includes enabling auto-merge or adding it to the merge queue), force-push or otherwise rewrite a remote branch, or change repository settings, rulesets, or SSH or auth keys. Agents open and verify PRs; Rue merges them.

## Working Style

- **Answers:** Bottom line up front, no preamble, self-contained (a link alone is not an answer). Ask for missing context (repro, environment, constraints) instead of guessing, and ask about the underlying goal when a request looks like an XY problem.
- **Calibrate Effort to the Cost of Being Wrong:** Hard-to-reverse decisions (architecture, crate boundaries, public APIs, on-disk formats) get in-depth analysis, explicit trade-offs, and the evidence that would change the conclusion; propose them to Rue with trade-offs and a recommendation, then **wait for Rue's decision**; never proceed by default. This includes new dependencies. Cheap-to-reverse changes (local refactors, naming, tests) are done directly. When work is intentionally partial, say what was left out and why it is enough for now.
- **Settings Live in `config.toml` (Rue, 2026-12-13):** Every option has a `config.toml` key with a documented default (`crates/ruvi/docs/options.md` and the example in `config.md`); `:set` only overrides it until Ruvi exits. The test `every_set_option_has_a_config_toml_key` fails when a `:set` option has no key.
- **Decision Log:** Record each architectural decision Rue makes as one short file in `docs/decisions/` (context, decision, rationale, rejected alternatives, `Rue, <date>`; see its `README.md`). Older decisions are in `ARCHITECTURE.md` §5. Read both before proposing changes to an area they cover, and reopen a decision only with new facts, naming them.

## Debugging

Before proposing a fix:

1. List the plausible hypotheses, not just the first one.
2. For each, name the check or test that would confirm or rule it out.
3. Run the checks, then fix the confirmed cause.
4. Add a regression test for the bug.

## Tests

Writing tests may be delegated, but every test must make clear what it verifies and why. Summarize what is covered in the PR description.

## Pull Requests

All work goes through pull requests. Every commit and tag must be signed (never use `--no-gpg-sign` or `-c commit.gpgsign=false`; if `ssh-agent` is unavailable and the signing key needs a passphrase, request it securely or ask Rue instead of bypassing signing). Hand Rue a PR link only when it is ready to approve: every job in `.github/workflows/ci.yml` passes (`ci-success` green) and nothing is left to fix.

**PR Queue Policy (Rue, 2026-12-14):** Organize open PRs from the same user (Rue) into a GitHub merge queue using a hybrid strategy so merging multiple PRs stays effortless:

- **Independent PRs** target `main` and use GitHub's native Merge Queue (already wired via `merge_group` in `.github/workflows/ci.yml`), with auto-merge when supported, both only on Rue's approval (rule 12), so approved PRs test and merge in sequence without manual branch updates.
- **Dependent PRs** stack on top of the prerequisite open PR's branch (`main ← PR #1 ← PR #2`) and list the stack order in each PR description; once a base PR merges, GitHub retargets the next layer to `main` so it can enter the Merge Queue.

Locally, the core checks are:

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --locked -- -D warnings`
- `cargo test --workspace --locked` (the Neovim oracle tests need the `nvim` version pinned in CI)
