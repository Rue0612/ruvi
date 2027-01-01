# Ruvi Architecture

## 1. Platforms, paths and stack

- Rust 2024, MIT or Apache-2.0, no `unsafe`, no Lua, no Vimscript.
- Only Linux is checked and released for now (decision 0080); macOS and Windows come later. OS-specific code sits behind `#[cfg]`, with a safe fallback.
- Config: `~/.config/ruvi/`. Data: `~/.local/share/ruvi/`. State and logs: `~/.local/state/ruvi/`. Full list: `:help xdg`.
- Tree-sitter grammars are packages, not part of the binary. A C compiler builds each one once, on install. Ruvi can also install them already compiled, but the list of those is still empty (decision 0083).
- Dependencies: `[workspace.dependencies]` in `Cargo.toml`.

## 2. Crates

The core is synchronous and headless. `tokio` runs only at the I/O edges, in `ruvi-protocols` and `ruvi`.

```mermaid
flowchart TD
    BIN["ruvi"] --> CORE["ruvi-core"]
    BIN --> MODAL["ruvi-modal"]
    BIN --> TUI["ruvi-tui"]
    BIN --> PROTO["ruvi-protocols"]
    MODAL --> CORE
    TUI --> CORE
    PROTO --> CORE
    CORE --> SDK["ruvi-plugin-sdk"]
    PROTO --> SDK
```

| Crate | Holds |
| :--- | :--- |
| `ruvi-core` | Text, transactions, extmarks, display map, editor state, Tree-sitter, diff, persistence, file watcher, packages, review and flow state, sandbox policy |
| `ruvi-modal` | Vim grammar, keymaps, search, Ex commands, Neovim oracle tests |
| `ruvi-tui` | `ui`: frontend-agnostic cell grid and widgets. `tui`: the terminal. No `tokio` |
| `ruvi-protocols` | `Content-Length` codec, LSP client, debug adapter client, plugin protocol, plugin host, the plugins' site filter and the sandboxes of their services |
| `ruvi` | Startup, CLI, config, clipboard, `:help`, built-in features, LSP and plugin wiring |

**Terminal first, GUI later.** Design every interface for the terminal, in a full window and in a split. A GUI only draws the same UI state.

## 3. Contracts, security and performance

### 3.1 Contracts

1. **Startup:** `fn main()` is synchronous. The first frame is drawn before Tokio, plugins or language servers start. Events are coalesced per frame.
2. **Edits:** every change is a `Transaction` with a buffer version, an undo step and an inverse. A file that is not UTF-8 opens lossily and refuses a normal save.
3. **State:** `ruvi-core` owns buffers, windows, tabs and scroll. Frontends read an immutable `RenderSnapshot`.
4. **Keys:** one `KeymapRegistry` with typed actions serves every mode, popup and key hint.
5. **Built-in features:** use the internal `Plugin` trait and its life cycle events.
6. **OS boundary:** private directories are `0700` and private files `0600`. Plugins start through `ruvi --sandbox-exec` (decision 0009), and so does a plugin's service, always in bubblewrap too. One `ruvi --services` for each user starts the services and the smaller sandboxes they ask for (decisions 0067 and 0071). It also runs the site filter of each service, and the port for the answer of a sign-in (decision 0073).
7. **External plugins:** `:help plugin-api` is the contract.

### 3.2 Security

- No shell: programs run with `Command::new`, never `sh -c`.
- Control, BiDi and other invisible characters show their code ([0037](./docs/decisions/0037-invisible-characters-show-their-code.md)).
- Language servers start only in trusted folders (`trusted_roots.toml`), and never in a plugin's folder ([0035](./docs/decisions/0035-language-servers-and-worktrees.md)).
- The debugger follows the same rule, and each expression is asked about ([0059](./docs/decisions/0059-the-debugger-talks-over-pipes.md)).
- Downloads use HTTPS and a SHA-256 check.
- A plugin gets a capability only if it asks for it and the user allows it.
- A plugin's service has its own list of capabilities and its own sandbox, one for each project ([0069](./docs/decisions/0069-the-sandbox-of-a-plugins-service.md)).
- A plugin and its service have limits of memory and processor, in a control group ([0144](./docs/decisions/0144-plugins-have-limits-of-memory-and-processor.md)).
- A sandbox that a plugin's service asks for never has more than the service ([0068](./docs/decisions/0068-a-service-asks-for-smaller-sandboxes.md)).
- `cargo deny` runs in CI.

### 3.3 Performance

- Cold start: under 15 ms to the first frame, checked in CI. The goal is less than 5 ms IN ANY OFFICIAL USE CASE.
- Key to frame: under 4 ms at p99 (goal).
- Idle CPU: 0%.
- Use the GPU to offload work when possible.
- Swarms used by plugins MUST NOT LAG and MUST BE SECURE, in ANY USE CASE.

### 3.4 Tests

- Neovim oracle (`RUVI_VIM_ORACLE=1`), property tests, `CellGrid` snapshots and mock LSP and plugin processes.

## 4. Defaults

- Options: `crates/ruvi/docs/options.md`. Keys: `crates/ruvi/docs/keys.md`. Planned features: `TASKS.md`.

## 5. Older decisions

New decisions go in `docs/decisions/`. These came before it:

- **Built from scratch:** no other editor joins a safe Rust TUI, a Vim grammar tested against Neovim and this workflow.
- **RPC plugins in an OS sandbox, not WASM (the sandbox is decision 0009):** WASM adds 20 to 30 MB, breaks many crates and makes UI and async work harder.
- **Every color comes from the theme:** the only defaults are in the built-in themes. The default one, `ruvi-dark`, is a theme file inside the executable (decision 0139).
- **Core vs. plugins:** what every IDE user needs is core (file tree, picker, key hints, statusline, tabline, LSP, debugger, Git, grammars). Plugins are for optional and external tools.
- **AI is a plugin:** it keeps HTTP and provider changes out of the core, and out of the startup time.
