ATENTION: extreme early stages. Expect things breaking. Also AI disclosure.

# Ruvi

A terminal text editor written in Rust (2024 edition), dual-licensed under **MIT OR Apache-2.0**, with `#![forbid(unsafe_code)]` enforced workspace-wide.

## Architecture

Ruvi is organized as a six-crate acyclic workspace:

| Crate | Responsibility |
| :--- | :--- |
| **`ruvi-core`** | Headless synchronous editor core: `ropey::Rope` buffers, atomic `Transaction` / `ChangeSet` edits, typed coordinates, `ExtmarkStore`, `DisplayMap` (soft-wrap + `breakindent`), `EditorState`, `RenderSnapshot`, `Clipboard` trait, and atomic `tempfile` file I/O (zero `crossterm`, zero `tokio`). |
| **`ruvi-modal`** | Modal editing state machine (`Normal`, `Insert`, `Command`, etc.), layered `KeymapRegistry` (`Popup > Buffer > ModeFiletype > Global`), typed `Action`/`OperatorHook`, Ex commands, and `RUVI_VIM_ORACLE=1` validation against headless Neovim (zero `crossterm`, zero `tokio`). |
| **`ruvi-tui`** | Terminal-agnostic `ui` module (`Frontend` trait, zero-steady-state-allocation `CellGrid`, C0/C1/BiDi sanitizer, viewport renderer) and `tui` backend (`crossterm` `use-dev-tty`, single-buffer DEC 2026 serializer, `Color::Reset`, colored undercurls, Kitty `CSI u`, bracketed paste, mouse, panic hook, `rustix` `SIGTSTP`) with zero `tokio`. |
| **`ruvi-protocols`** | Protocol boundary crate reserved for LSP, DAP, JSON-RPC, MCP, and tool discovery. |
| **`ruvi-plugin-api`** | What plugins build against: the `Plugin` trait, `PluginSpec` (startup or lazy), `PluginHost`, lifecycle events and host requests, re-exporting `ruvi-core` / `ruvi-modal` / `ruvi-tui`, so a plugin can live in its own repository. |
| **`ruvi`** | Synchronous first-frame-first binary (`fn main()`), `AppEvent` burst coalescing, `<C-z>`/`SIGCONT` terminal re-arming, `$EDITOR` CLI (`file:line:col`, `+line`, piped `stdin` + `/dev/tty`, `:cq`), lazy `arboard` clipboard, XDG `config.toml` + `themes/*.toml` (`inherits` + built-in `catppuccin-mocha`), `trusted_roots.toml`, and `tracing` logging to `~/.local/state/ruvi/ruvi.log`. |

## Build & Verification

```bash
# Release binary
cargo build --release

# Workspace unit and integration tests
cargo test --workspace

# Modal behavior oracle validation against headless Neovim
RUVI_VIM_ORACLE=1 cargo test -p ruvi-modal

# Lints (zero warnings)
cargo clippy --workspace --all-targets -- -D warnings

# Documentation (zero warnings)
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

# License, advisory, and dependency checks
cargo deny check
```
# ruvi
# ruvi
