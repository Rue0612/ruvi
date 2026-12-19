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

A modal terminal editor in Rust built around **out-of-process supervised plugins**, **Bubblewrap + Landlock sandboxing**, and **Git worktree isolation**.

> **Early stage:** Ruvi is under active development — expect rough edges and breaking changes.
>
> Looking for the AI coding harness? It is a separate, first-party external plugin, [ruvi-harness](https://github.com/Rue0612/ruvi-harness): agent worktrees and the agent sandbox today, agent orchestration **coming soon** (see [ADR 0008](./docs/decisions/0008-ai-harness-plugin.md)).

![Demo GIF showing Ruvi with Tree-sitter highlighting, File Tree, modal editing, live substitute preview, and a sandboxed JSON-RPC plugin](./docs/demo.gif)

## Why Ruvi?

Most modal editors either run plugins in-process (one misbehaving plugin freezes the UI) or treat external tools as untyped text pipes. Ruvi is designed from the ground up as a fast, crash-isolated host for heavy workflows (LSPs, live text streams, and AI agents):

- **Supervised out-of-process plugins:** Plugins run as separate processes over JSON-RPC 2.0 (`Content-Length` framing) with health monitoring, crash backoff/quarantine, and real-time text streams — if a plugin crashes, the editor stays alive.
- **Real sandboxing:** Built-in Bubblewrap (`bwrap`) + Linux Landlock execution sandbox with capability grants (`allow = [...]`), scrubbed environment variables, read-only `.git` protection, and Git worktree isolation for autonomous tools.
- **Vim grammar, tested against Neovim:** Modal editing, motions, visual modes, live `:substitute` preview, and Ex commands validated with headless Neovim oracle tests (`RUVI_VIM_ORACLE=1`) and property-based testing (`proptest`).
- **Zero AI bloat in core (other than the code lol):** The editor stays lean, synchronous on startup, and `#![forbid(unsafe_code)]` workspace-wide; AI workflows live in optional external plugins consuming the standard plugin API.

## Official Plugins

- **[AI Coding Harness (`ruvi-harness` / `ruvi-harnessd`)](https://github.com/Rue0612/ruvi-harness)** — First-party multi-crate harness workspace (standalone `collective` memory/cartography crate, zero-trust 3-zone `bwrap` + Landlock supervisor daemon `ruvi-harnessd`, thin Ruvi plugin `ruvi-harness`, native ACP + out-of-tree provider drivers for Antigravity, Claude, and OpenCode, portable `TaskCapsule` handoffs, and layered `review/*` + `ui/flow/*` walkthroughs; see [`docs/harness-architecture.md`](./docs/harness-architecture.md) and [ADRs 0008, 0012, 0015–0018](./docs/decisions/)).
- **[MCP Editor Bridge (`ruvi-mcp`)](https://github.com/Rue0612/ruvi-mcp)** — Generic external MCP plugin letting any MCP-capable agent inspect open buffers, diagnostics, and selections and propose edits through Ruvi's interactive review UI ([ADR 0007](./docs/decisions/0007-ai-bridge-mcp-plugin.md)).

## Architecture & Engineering

Ruvi is structured as a five-crate acyclic Rust 2024 workspace (`ruvi-core`, `ruvi-modal`, `ruvi-protocols`, `ruvi-tui`, `ruvi`), dual-licensed under **MIT OR Apache-2.0**, with `#![forbid(unsafe_code)]` enforced workspace-wide.

- **Architecture overview:** [`ARCHITECTURE.md`](./ARCHITECTURE.md)
- **AI harness architecture & research:** [`docs/harness-architecture.md`](./docs/harness-architecture.md) & [`docs/harness-review-guide.md`](./docs/harness-review-guide.md)
- **Plugin API:** [`crates/ruvi/docs/plugin-api.md`](./crates/ruvi/docs/plugin-api.md)
- **Package manager & lockfile:** [`crates/ruvi/docs/packages.md`](./crates/ruvi/docs/packages.md)
- **Brand guide (logo, icons, colors):** [`docs/brand/`](./docs/brand/README.md)
- **Design decisions (ADRs):** [`docs/decisions/`](./docs/decisions/) — including [Bubblewrap + Landlock sandboxing](./docs/decisions/0009-bubblewrap-over-landlock.md), [Agent Worktrees](./docs/decisions/0005-agent-worktrees.md), [JSON-RPC plugin wire format](./docs/decisions/0001-plugin-wire-format-json.md), and [External AI Harness](./docs/decisions/0008-ai-harness-plugin.md).

## Quick Start

Linux and macOS:

```sh
curl -fsSL https://github.com/Rue0612/ruvi/releases/latest/download/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1 | iex
```

The scripts check the SHA-256 of the download and install into a user directory without `sudo`; see [`crates/ruvi/docs/install.md`](./crates/ruvi/docs/install.md) (`:help install`) for flags, updating, uninstalling and building from source (`cargo install --locked --path crates/ruvi`).

### Installing External Plugins

Plugins are declared in `~/.config/ruvi/config.toml` with explicit capability grants and locked in `packages.lock`:

```toml
[plugin.example]
url     = "https://github.com/someone/ruvi-example"
version = "0.1"
allow   = ["ui", "editor-read"]
```

Then run `ruvi --sync` (or manage grammars, language servers, and plugins interactively via `:Packages`). Once published, the first-party AI harness will install the exact same way.

## Development & Verification

```bash
cargo build --release --locked
cargo test --workspace --locked
RUVI_VIM_ORACLE=1 cargo test -p ruvi-modal --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo deny check
```

## Transparency & Sponsorship

Ruvi started as a stress-test of AI-assisted development and evolved into a daily-driver effort guided by strict architecture, ADRs, `#![forbid(unsafe_code)]`, and automated oracle/regression tests.

If Ruvi or its ecosystem saves you time, consider supporting development via **[GitHub Sponsors](https://github.com/sponsors/Rue0612)** — sponsorships go directly toward covering API/AI costs used to build and test the editor and its plugins.

[![Sponsor @Rue0612 on GitHub Sponsors](https://img.shields.io/badge/Sponsor-%40Rue0612-ea4aaa?style=for-the-badge&logo=githubsponsors&logoColor=white)](https://github.com/sponsors/Rue0612)

## License

Licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](./LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](./LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
