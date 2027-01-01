<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./docs/brand/svg/ruvi-wordmark-dark.svg">
    <img alt="ruvi" src="./docs/brand/svg/ruvi-wordmark-light.svg" height="96">
  </picture>
</h1>

[![CI](https://img.shields.io/github/actions/workflow/status/Rue0612/ruvi/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Rue0612/ruvi/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square)](#license)
[![GitHub Stars](https://img.shields.io/github/stars/Rue0612/ruvi?style=flat-square&logo=github&label=Stars)](https://github.com/Rue0612/ruvi/stargazers)
[![GitHub Sponsors](https://img.shields.io/github/sponsors/Rue0612?style=flat-square&logo=githubsponsors&logoColor=white&color=ea4aaa&label=Sponsor)](https://github.com/sponsors/Rue0612)

A blazingly secure, blazingly fast, Vim-style terminal editor for power users, written in Rust, with sandboxed plugins that run outside the editor process.

> **Early stage:** expect rough edges and breaking changes.

![Demo GIF showing Ruvi with Tree-sitter highlighting, File Tree, modal editing, live substitute preview, and a sandboxed JSON-RPC plugin](./docs/demo.gif)

## Why Ruvi?

- **Plugins can't take the editor down.** Each one is a separate process that Ruvi watches and restarts.
- **Real sandboxing.** On Linux, plugins run under Landlock and Bubblewrap, with only the permissions you grant. Where there's no sandbox, such as macOS, a plugin doesn't start unless you allow it.
- **Real Vim grammar.** Motions, operators and Ex commands are tested against headless Neovim.
- **No AI in the core** (other than the code lol). AI tools are optional plugins.

## Install

```bash
cargo install --locked --path crates/ruvi
ruvi
```

## Official Plugins

- [ruvi-home](https://github.com/Rue0612/ruvi-home): the start screen. The default config already lists it.
- [ruvi-harness](https://github.com/Rue0612/ruvi-harness): AI agents, each in its own sandbox and Git worktree. Its [Claude Code driver](https://github.com/Rue0612/ruvi-harness-claude-driver) runs Claude Code as an agent.
- [ruvi-github](https://github.com/Rue0612/ruvi-github): lists the open pull requests of the project, for you to read them in Ruvi, and opens the ones of the reviews you accept. No release yet.
- [ruvi-mcp](https://github.com/Rue0612/ruvi-mcp): lets any MCP agent read the editor and propose edits for review.

List a plugin in `~/.config/ruvi/config.toml`, then run `ruvi --sync` or `:packages`:

```toml
[plugin.example]
url     = "https://github.com/someone/ruvi-example"
version = "0.1"
allow   = ["ui", "editor-read"]
```

## Docs

- `:help` in the editor, or [`crates/ruvi/docs`](./crates/ruvi/docs/index.md)
- [Architecture](./ARCHITECTURE.md), [decisions](./docs/decisions/) and [tasks](./TASKS.md)
- [Plugin API](./crates/ruvi/docs/plugin-api.md) and [brand guide](./docs/brand/README.md)

## Development

```bash
cargo test --workspace --locked
RUVI_VIM_ORACLE=1 cargo test -p ruvi-modal --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo deny check
```

## Sponsor

Sponsorships pay for the AI and API costs of building Ruvi and its plugins.

[![Sponsor @Rue0612 on GitHub Sponsors](https://img.shields.io/badge/Sponsor-%40Rue0612-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white)](https://github.com/sponsors/Rue0612)

## License

[Apache-2.0](./LICENSE-APACHE) or [MIT](./LICENSE-MIT), at your option. Contributions are dual licensed the same way, with no additional terms.
