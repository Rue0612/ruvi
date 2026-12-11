# Ruvi Agent Guidelines

Canonical project specifications live in `ARCHITECTURE.md`, `TASKS.md`, and `deny.toml`.

## Communication & Language

- Communicate with the user (Rue) in **Portuguese**.
- Write all code, comments, identifiers, `rustdoc`, and repository documentation in **English**.

## Operational Rules

1. **Explain Before Any Permission Prompt:** Before invoking any action that triggers a user permission prompt (especially `BypassSandbox: true`, network access, `cargo fetch`, or dependency updates/installations), explain clearly in Portuguese *what* command is needed and *why*, and wait for Rue's explicit go-ahead. Stay inside the sandbox by default.
2. **Zero Known CVEs:** Do not introduce or update dependencies with known CVEs or security advisories. Keep `[advisories] ignore = []` in `deny.toml`. Whenever adding or updating crates (after an approved fetch), verify advisories cleanly (`cargo deny check advisories` / `cargo audit` using a writable `CARGO_HOME` or approved advisory check) alongside `cargo deny --offline check licenses bans sources`, and report any advisory immediately instead of ignoring it.
3. **Dependency Policy:** Add a crate only when it is clearly needed and std or an existing dependency cannot do the job. A new crate must be widely used or from a well-known maintainer or organization (for example BurntSushi, dtolnay, tokio-rs, rust-lang, rustls, tree-sitter), actively maintained (a release within roughly the last year), and licensed under the `deny.toml` allow list. Prefer pure Rust, and disable default features and enable only what is used (an unneeded default feature once pulled in the unmaintained `atomic-polyfill`). Never add a git or path dependency from outside the workspace, never use `[advisories] ignore`, and never commit a crate that `cargo deny` flags as vulnerable, unmaintained or yanked. Justify every new dependency in the PR description.
4. **Colors Come From The Theme:** Never hardcode a color in UI code. Every color is a named `UiTheme` key that theme files can override, with its default in the built-in Catppuccin Mocha theme; document new keys in `crates/ruvi/docs/config.md`. The test `crates/ruvi/tests/theme_colors_only.rs` enforces this.
5. **Architecture & Gates:** Preserve Rust 2024 edition, `#![forbid(unsafe_code)]` workspace-wide, zero `tokio` in `ruvi-core`/`ruvi-modal`/`ruvi-tui`, and the `--release` cold-start `< 15 ms` budget.
5. **Licenses (Rue, 2026-12-11):** Dependencies must be MIT or Apache-2.0 (or a permissive equivalent in the `deny.toml` allow list). No MPL, GPL or other copyleft. CI enforces this with `cargo deny` (`[licenses] allow`, no `exceptions`).
