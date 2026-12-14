# Ruvi (`ruvi`) — Orchestrator Task Plan

## Orchestrator Protocol

1. **Disjoint Path Ownership:** Never edit outside a task's `Owned Paths` without coordinator approval; tasks in the same `Parallel Wave` touch disjoint modules so agents run conflict-free.
2. **Coordinator Shared Ownership:** The Coordinator (or wave-boundary integration step) exclusively owns shared manifest/barrel/wiring files (`Cargo.toml` root & crates, `lib.rs`, `crates/ruvi/src/features/mod.rs`, `main.rs` wiring). `T1.1` pre-declares `[workspace.dependencies]`.
3. **Contract Freeze Before Fan-Out:** Foundation waves (`1A`–`1D`, `2A`) freeze the 6 architectural contracts before parallel waves fan out.
4. **Mandatory Gate:** Every task must satisfy `#![forbid(unsafe_code)]`, `cargo test -p <crate>`, `cargo clippy --workspace --all-targets -- -D warnings`, and its `Verify` check.
5. **Cross-Platform Compatibility:** Maintain compatibility across **Linux**, **macOS**, and **Windows** (primary focus: **Linux — CachyOS / Niri**); gate Unix/Linux-only APIs (`0700`/`0600` file modes, signals, Unix sockets, `landlock`) behind `#[cfg(unix)]` / `#[cfg(target_os = "linux")]` with safe cross-platform fallbacks.
6. **Explain Before Any Permission Prompt:** Never trigger an unsandboxed command (`BypassSandbox: true`), network call, or dependency fetch/update without first explaining to Rue in Portuguese why it is needed and receiving explicit approval.
7. **Core vs. Plugin Rule (Rue, 2026-12-11):** Whatever every IDE user needs is core and ships in the `ruvi` repository and binary: the modules under `crates/ruvi/src/features/` are built-in features (file tree, which-key, statusline, tabline, picker, LSP, DAP, git, editing kit), compiled in and configured via TOML; they use the internal `Plugin` lifecycle trait only for wiring and lazy setup. Only optional or external integrations (the two official AI plugins `ruvi-mcp` and `ruvi-harness`, decisions 0007/0008/0012/0015) are real plugins: out-of-process JSON-RPC, installed separately.
8. **Zero Known CVEs:** Keep `[advisories] ignore = []` in `deny.toml`; never add or upgrade a crate with known CVEs, and run an advisory check whenever dependencies change.
9. **Living `:help` (Rue, 2026-12-11):** Every task that adds or changes a config option, key, command or feature updates the embedded `:help` docs in the same PR, so `:help` always documents everything Ruvi can do (see `T3.6`).

```mermaid
flowchart LR
    W1A["1A: T1.1 Workspace+DryRun"] --> W1B["1B: T1.2 Core+DisplayMap+InputEdit"]
    W1B --> W1C["1C (Parallel): T1.3 TUI | T1.4 Modal"]
    W1C --> W1D["1D: T1.5 Binary+Config+Clipboard"]
    W1D --> W2A["2A (Parallel): T2.1 SingleBuf Vim+Oracle | T2.2 Splits+QF+Diff"]
    W2A --> W2B["2B (Parallel): T2.3 Persist | T2.4 Search+Ex+Confirm+Help | T2.5 Watch+EC | T2.6 FileTree"]
    W2B --> W3A["3A (Parallel): T3.1 TS Grammar Packages+Foldtext | T3.2a PluginTrait+Chrome"]
    W3A --> W3B["3B (Parallel): T3.2b EditKit+Term | T3.3 Picker | T3.5 Gitsigns | T3.6 Help"]
    W3B --> W4A["4A: T4.1 Protocols+LSP+Tools"]
    W4A --> W4B["4B (Parallel): T4.2a LSP+ToolsUI | T4.2b Comp+Format+Lint [Beta 0.1]"]
    W4B --> W5A["5A: T5.1 DAP"]
    W4B --> W5P["5P (Parallel w/ M5): T6.1 Worktrees | T6.3 Anim"]
    W5A --> W5B["5B: T5.2 DAP UI+Runner"]
    W5B --> W5C["5C: T5.3 RPC+MCP AgentDebug"]
    W5C --> W6A["6A: T6.4 Telemetry+Audit [Beta 0.2]"]
    W5P --> W6A
    W6A --> V1["v1: T7.1-T7.6 RPC+LiveStream, Landlock, Lazy, AI Plugins"]
```

---

## Stage 1 — Beta 0.1: Daily Driver (M1–M4)

### M1: Workspace & Vertical Slice
| ID | Owned Paths | Depends On | Wave | Deliverable | Verify |
| :--- | :--- | :--- | :---: | :--- | :--- |
| `T1.1` | `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, crate stubs | — | `1A` | 5-crate workspace (Rust 2024), `unsafe_code = "forbid"`, `[profile.release]` (`lto="thin"`, `codegen-units=1`, `strip="symbols"`), pre-declared `[workspace.dependencies]` (`tree-sitter`, 13 grammars, `lsp-types` `proposed`, `rmcp`+`schemars`, `gix`, `crossterm` `use-dev-tty`, `arboard` `wayland-data-control`, `rustix`, `rlimit`), `deny.toml`. | `cargo check --workspace && cargo deny check` passes cleanly. |
| `T1.2` | `crates/ruvi-core/src/{buffer,coords,tx,extmarks,display_map,editor,io}.rs` | `T1.1` | `1B` | Typed coords, `ropey::Rope` w/ O(1) `Rope::clone()`, `Transaction`/`ChangeSet` (`BufferVersion(u64)`, Insert undo group, `Transaction::invert()`, `InputEdit` deltas), `ExtmarkStore`, **`DisplayMap`** (`wrap=true`+`breakindent`), `EditorState` IDs/`RenderSnapshot`, `Clipboard` trait, `tempfile` atomic save (CRLF/BOM, non-UTF-8 guard), `(dev, ino)` dedup, binary/large-file guard. | `proptest` invariants on `Transaction`/`InputEdit`/UTF-8/UTF-16/`DisplayMap`. |
| `T1.3` | `crates/ruvi-tui/**` | `T1.2` | `1C` | **No `tokio`:** `ui` (`Frontend` trait, zero-alloc `CellGrid`) + `tui` (`crossterm` `use-dev-tty`, single-`Vec<u8>` flush, `Color::Reset`, undercurls, DEC 2026, Kitty `CSI u`, Bracketed Paste, Focus Events, `EnableMouseCapture` `mouse="a"`, `listchars` `» `/`·`/`␣`, C0/C1/BiDi sanitizer, panic & `rustix` `SIGTSTP`). | Golden `CellGrid` snapshots + escape-injection + mouse tests pass. |
| `T1.4` | `crates/ruvi-modal/src/{lib,scopes,actions}.rs`, `tests/oracle/**` | `T1.2` | `1C` | Core `Normal`/`Insert`/`Command`, `KeymapRegistry` + typed `Action`/`CommandId` + `OperatorHook`, layered scopes (`Popup > Buffer > Mode/FT > Global`), `RUVI_VIM_ORACLE=1` harness (`nvim --headless --clean -u NONE`). | `RUVI_VIM_ORACLE=1 cargo test -p ruvi-modal` passes base motions. |
| `T1.5` | `crates/ruvi/src/{main,config,theme,cli,clipboard}.rs` | `T1.3`, `T1.4` | `1D` | Sync `fn main()` First-Frame-First boot, `AppEvent` coalescing, `SIGCONT` re-arm, `clipboard.rs` (long-lived lazy `arboard`), piped `stdin` (`IsTerminal` + `/dev/tty`) & non-TTY `stdout` guard, CLI `file:line:col`/`+line`, `<leader>uw`, Layer 1+2 `config.toml` + `themes/*.toml` (`inherits`), `trusted_roots.toml`, `tracing` → `ruvi.log`. | `--release` cold-start `< 15 ms` + theme inheritance + CLI tests pass. |

### M2: Full Vim Grammar & Core Editing
| ID | Owned Paths | Depends On | Wave | Deliverable | Verify |
| :--- | :--- | :--- | :---: | :--- | :--- |
| `T2.1` | `crates/ruvi-modal/src/{grammar,motions,macros}.rs`, `crates/ruvi-core/src/registers.rs` | `T1.5` | `2A` | Single-buffer Vim grammar (`[count]["reg]<op>[count]<motion\|textobj>`), `gj`/`gk`, Visual char/line/block, dot-repeat, macros `q`/`@`, marks, registers + `unnamedplus`. | Single-buffer `RUVI_VIM_ORACLE=1` suite (`--clean -u NONE`) passes 100%. |
| `T2.2` | `crates/ruvi-core/src/{layout,quickfix,diff}.rs` | `T1.5` | `2A` | Binary-tree splits & tabpages, `<C-Arrows>`, `scrollbind` diff splits, `QuickfixList`/`LocationList`, jump/change lists, shared `imara-diff` engine. | Split/quickfix/`scrollbind` + diff hunk + oracle split/jumplist tests pass. |
| `T2.3` | `crates/ruvi-core/src/persistence/**` | `T2.1`, `T2.2` | `2B` | `postcard`+`lz4_flex` `undofile`, centralized `recovery/`, `state.bin` (MRU, history, global marks, last cursor), `0700`/`0600` perms. | Round-trip persistence & file-perm tests pass. |
| `T2.4` | `crates/ruvi-modal/src/{search,ex}.rs`, `crates/ruvi/src/help.rs`, `crates/ruvi/docs/**` | `T2.1`, `T2.2` | `2B` | Rust `regex` search (`/`/`?`/`n`/`N`/`*`/`#`, `ignorecase`/`smartcase`), `:s` w/ `inccommand=split`, `:ex` + `:confirm` + `:cq`, embedded Markdown `:help` (`include_str!`). | Search/`:s`/`:ex` oracle + `:confirm` + `:cq` exit-code tests pass. |
| `T2.5` | `crates/ruvi-core/src/{watcher,project}.rs` | `T2.2` | `2B` | Ignore-safe `notify` watcher (open files + `.git/HEAD`/`.git/index` + theme dir events, 250 ms debounce, dirty `WARN`), root detection, `ec4rs` `.editorconfig` (theme hot-reload wired at wave integration). | Core watcher reload/dirty-warn + `.editorconfig` tests pass. |
| `T2.6` | `crates/ruvi/src/features/file_tree.rs` | `T2.1`, `T2.2` | `2B` | Floating rounded explorer (`\` toggle/close) with CRUD (`a/r/d/c/x/p/y/H//`), `trash` XDG delete, and extensible badge/rename-hook traits (wired into `Plugin` bus in `T3.2a`, Git badges in `T3.5`, diagnostic badges + LSP `willRenameFiles` in `T4.2a`). | CRUD + Trash + `Popup` scope + float snapshot tests pass. |

### M3: Tree-sitter, Navigation & Git
| ID | Owned Paths | Depends On | Wave | Deliverable | Verify |
| :--- | :--- | :--- | :---: | :--- | :--- |
| `T3.1` | `crates/ruvi-core/src/treesitter/**`, `crates/ruvi-core/src/foldtext.rs` | `T2.3`–`T2.6` | `3A` | No grammars in the binary: installable grammar packages (`$XDG_DATA_HOME/ruvi/grammars/<lang>/` with `grammar.toml` + `src/parser.c` + `queries/*.scm`, compiled once via `tree-sitter-loader` with the system C compiler, loaded lazily per filetype, removable or `disabled`; `rust` installed by default), `ruvi grammar install/remove`, `ParseOptions::progress_callback` + viewport-only `QueryCursor::*_with_options`, folds (`<leader>z/Z/O`) + indent, Rue's `foldtext` (all 9 `fold_summary_check.lua` cases, semantic-token provider trait, `MAX_CACHED_FOLDS=256`) + fold oracle tests. | Highlight, 9 `fold_summary` cases, `progress_callback` timeout & fold oracle pass. |
| `T3.2a` | `crates/ruvi/src/plugin.rs`, `crates/ruvi/src/features/which_key.rs`, `crates/ruvi-tui/src/ui/statusline.rs`, `statuscolumn` | `T2.3`–`T2.6` | `3A` | Internal `Plugin` trait + lifecycle event bus (adapting `file_tree`), `which_key` (0 ms, Rue's 7 groups: `<leader>s/t/o/a/u/h` + `gr`), built-in `statusline` (`[statusline] style = "modern"` default, Rue's mini.statusline layout: mode / devinfo / filename / fileinfo / search + `LINE:COL`, per-mode catppuccin colors, width truncation, TOML-configurable), built-in Neovim-style tabline (only with 2+ tabs, `showtabline` option; no bufferline by default), `statuscolumn`. No extra buffer/tab keymaps (Rue's config has none): Vim's `:bn`/`:bp`/`:bd`, `gt`/`gT`, `:tabnew`/`:tabclose`, and the `<leader><leader>` buffer picker (`T3.3`). `<leader>b`/`<leader>B` stay Debug breakpoints. | Statusline/tabline snapshot + plugin bus tests pass. |
| `T3.2b` | `crates/ruvi/src/features/editing_kit/**`, `crates/ruvi/src/features/external_term.rs` | `T3.2a` | `3B` | Modular `editing_kit` (`ai` `n_lines=500`, `surround` `sa/sd/sr` keeping core `s`, `autopairs`, `guess_indent`, `ibl`, `todo_comments` `signs=false`, `yank_hl`) + `external_term` (`<leader>tt` in `% :p:h` via `Command::new`). | Textobject, surround `sa/sd/sr` & `% :p:h` launcher tests pass. |
| `T3.3` | `crates/ruvi/src/file_index.rs`, `crates/ruvi/src/features/picker.rs` (the file picker, `<leader>sf`, is done; other pickers follow) | `T3.1`, `T3.2a` | `3B` | Shared file-index engine (`ignore` walker, small in-house fuzzy ranker (no MPL dependency)) used by the picker and the file tree, which stay separate UIs (the tree's `/` filters it; the picker's `<C-t>` reveals a file in it). `grep-searcher`+`grep-regex` picker (`<leader>sf/sg/sw(n,v)/sh/sk/sc/ss/sd/sr/s./sT/sn/<leader>//s/`, `<leader><leader>` buffers, `git_status` picker, live theme preview, `:help`), `ui_select`, auto-wrap `ui_input` (max 60x10). | Ranking, `ui_input` wrap, live theme preview & `Popup` scope tests pass. |
| `T3.5` | `crates/ruvi/src/features/gitsigns.rs` | `T3.1`, `T3.2a` | `3B` | `gix` reads + `imara-diff` + `Command::new("git")` for safe `.git/index` partial hunk staging, Visual `<leader>hs/hr`, `scrollbind` `<leader>hd/hD` + diff `]c/[c`, `ub/uD`, plus Git status badges fed into `file_tree`. | Temp git repo integration test passes. |
| `T3.6` | `crates/ruvi/src/help.rs`, `crates/ruvi/docs/**` | `T2.4`, `T3.2a` | `3B` | Complete `:help` reference (Rue, 2026-12-11): every `config.toml` option and `[table]` with type, default and example; theme keys; every key mapping and `:` command by mode; features (file tree, which-key, statusline/tabline, folds, grammar packages + `ruvi --install-grammar`, search/`:s`, splits/quickfix/diff, persistence, watcher); CLI flags. `:help <topic>` jumps to any option, key or command name; a `:help index` lists all topics. Kept current by protocol rule 9. | Test that every `RuviConfig` field, theme key, default keymap and ex command has a `:help` entry; tag lookup tests pass. |

### M4: LSP, Completion, Format & Tools (Daily Driver Gate)
| ID | Owned Paths | Depends On | Wave | Deliverable | Verify |
| :--- | :--- | :--- | :---: | :--- | :--- |
| `T4.1` | `crates/ruvi-protocols/src/{lib,codec,lsp,tools}.rs` | `T3.2b`, `T3.3`, `T3.5` | `4A` | Shared `Content-Length` codec (`AsyncRead+AsyncWrite`), `lsp` (`lsp-types` `proposed`, `rust-analyzer`/`clangd`/`jsonls`/`taplo`/`lua_ls`, Trust gate, `BufferVersion`, `$/cancelRequest`, `positionEncoding`, multi-server), `tools` (`$PATH` + `tools.extra_paths` incl. optional Mason bin, 1-cmd hints — never inline `sudo`, `codelldb` GitHub/AUR recipe). | Mock stdio LSP + stale-response drop + UTF-16 + Trust gate + `extra_paths` tests pass. |
| `T4.2a` | `crates/ruvi/src/lsp/`, `crates/ruvi/src/features/tools_ui.rs` | `T4.1` | `4B` | LSP attach/Trust prompt, `gr*` + `gra` (`n,x`), `K` hover Markdown float, diagnostics (`update_in_insert=false`, rounded `if_many` float, `virtual_text`, undercurl `>= WARN`, `[d`/`]d` auto-float, `<leader>q` `LocationList`), `CursorHold`, `<leader>uh`, `LspTokenUpdate` `foldtext` invalidation, `:Tools`/`:CheckHealth` UI, plus diagnostic badges & LSP `willRenameFiles` hook fed into `file_tree`. | Hover, diagnostic loclist, `foldtext` invalidation & Trust UI tests pass. |
| `T4.2b` | `crates/ruvi/src/features/{completion,snippets,fidget,formatting_lint}.rs` | `T4.1` | `4B` | `Select` mode + snippet tabstops, `blink.cmp` (`lsp`/`path`/`snippets`, shared in-house fuzzy ranker, `super-tab`+`<C-y>`, `<C-space>` docs, signature help, Nerd Font icons), `fidget`, `conform` (`timeout_ms=500`, `lsp_format="fallback"`, `:ConformInfo`, Visual `<leader>f`, C/C++ save off), `markdownlint` (`modifiable` only). | Snippet jump, C/C++ save exclusion, `modifiable` lint & `fidget` snapshots pass. |

---

## Stage 2 — Beta 0.2: Power Features & Debug Bridge (M5–M6)

| ID | Owned Paths | Depends On | Wave | Deliverable | Verify |
| :--- | :--- | :--- | :---: | :--- | :--- |
| `T5.1` | `crates/ruvi-protocols/src/dap/**` | `T4.2a`, `T4.2b` | `5A` | Lean custom `serde` `codelldb` schema over `Content-Length` TCP (`dap/types.rs`), Workspace Trust gate, breakpoints/logpoints, stepping, read-only inspect vs confirmed `eval`. | Mock DAP TCP + logpoint + eval-guard tests pass. |
| `T5.2` | `crates/ruvi/src/features/{dap,dap_ui,rust_workflow}.rs` | `T5.1` | `5B` | Unified Cargo+Tree-sitter target discovery (`<F5>`/`<leader>dd`/`<leader>dr` Re-run last debug + runnables/tests), non-destructive `<F7>`, Inline Virtual Values (`ExtmarkStore`), `K` debug variable tree, persistent breakpoints (`state.bin`). | Target discovery, Inline Virtual Values & split-restore snapshots pass. |
| `T5.3` | `crates/ruvi-protocols/src/rpc.rs`, `crates/ruvi/src/features/agent_debug.rs` | `T5.2` | `5C` | Unix socket RPC (`0700` dir-before-bind, `/tmp` UID/mode check, `SO_PEERCRED`, 8 MB cap, `ruvi.info`, `ruvi rpc reload`, gated `debug.*`), `󰚩●` badges, `<leader>dp` (MCP bridge moved out of core to `ruvi-mcp`, decision 0007). | UID/oversized-frame rejection, default-deny `debug.*`, multi-instance & live step sync pass. |
| `T6.1` | `crates/ruvi/src/features/git_worktrees.rs` | `T4.2a`, `T4.2b` | `5P` | Multi-Branch & Worktree Inspector (`<leader>gb`/`<leader>gw`) via `gix`+`imara-diff` in-memory cross-branch diffs + `Command::new("git")` for `worktree add/remove`, statusline badge (runs in parallel w/ M5!). | Multi-branch/worktree temp repo verifies zero working-tree mutation. |
| `T6.3` | `crates/ruvi-tui/src/ui/anim.rs` | `T4.2a`, `T4.2b` | `5P` | Interruptible 60–120 Hz animations (smooth scroll, `smear-cursor`, yank fade, jump pulse, float slide, tab indicator — runs in parallel w/ M5!). No `oil` buffer: the built-in file tree is the only file manager (Rue, 2026-12-11). | Keypress-interruption/idle-disarm tests pass. |
| `T6.4` | `crates/ruvi/src/telemetry.rs`, `benches/**` | `T5.3`, `T6.1`, `T6.3` | `6A` | `:WhySlow` / `:FlightRecorder`, `cargo deny`/`audit`, escape-injection fuzz, `--release` startup (`<15 ms`) & key-to-frame (`<4 ms` p99) benchmarks, Rue parity sign-off. | Benchmarks meet budgets; zero audit/clippy issues. |

---

## Stage 3 — v1: Dynamic Rust RPC Plugin Ecosystem & AI Harness (M7)

| ID | Owned Scope | Depends On | Wave | High-Level Deliverable |
| :--- | :--- | :--- | :---: | :--- |
| `T7.1` | `ruvi-core::{plugin_api,review,flow}`, `ruvi-protocols::plugin`, `ruvi::external_plugins` | `T6.4` | `7A` | **[Done on `main`; layered `ui/flow` map extension tracked under ADR 0018]** External Plugin API v1 over JSON-RPC stdio (`Content-Length`): `editor/*`, `editor/stream/{open,write,close}`, `tab/open`, `ui/*`, `ui/confirm`, `ui/flow/*` (`step`/`map`, code anchors, inline inputs), `review/*` (`side_by_side`/`inline` shared state), `packages/*` (`:help plugin-api`, decisions 0001–0003, 0013, 0018). |
| `T7.2` | `ruvi-core::sandbox`, `ruvi::{plugin,sandbox_exec,cli}` | `T7.1` | `7B` | **[Done on `main`]** Out-of-process plugin supervisor/watchdog w/ crash backoff & quarantine + zero-`unsafe` `ruvi --sandbox-exec` trampoline (`landlock` + `rustix::process::setrlimit` + `CommandExt::exec()`) inside `bubblewrap` when installed (decisions 0006, 0009, 0013). |
| `T7.3` | `ruvi-core::packages`, `ruvi::{packages,features::packages}` | `T7.2` | `7C` | **[Done on `main`]** Prebuilt-release plugin & package installer (git source at locked release + prebuilt platform executable verified via SHA-256 against `packages.lock`; Ruvi never builds plugins, decision 0014) + `:Packages` UI. |
| `T7.4` | `ruvi::config` | `T7.2` | `7C` | Layer 3 programmable Rust user config (`~/.config/ruvi/src/main.rs`) running as a managed local RPC plugin. |
| `T7.5` | `ruvi-core`, `ruvi-protocols`, `ruvi-tui` | `T7.3` | `7D` | Expanded Tree-sitter grammar packs, full `mason-org/mason-registry` downloader, optional `ruvi-gui` PoC over `ruvi-tui::ui::Frontend`. |
| `T7.6` | Official external repositories (`ruvi-mcp`, `ruvi-harness`, plus out-of-tree drivers) | `T7.3` | `7D` | Official external AI ecosystem (decisions 0007, 0008, 0012, 0015–0017; full design in `docs/harness-architecture.md`): **`ruvi-mcp`** (generic MCP bridge) and **`ruvi-harness`** 4-crate workspace (`collective` standalone crate, `ruvi-harness-sandbox`, `ruvi-harnessd` user supervisor daemon with 3-zone zero-trust sandboxing, N:N task-repo orchestration, portable `TaskCapsule`, native ACP + out-of-tree `ruvi-harness-driver` drivers `ruvi-antigravity`/`ruvi-claude`/`ruvi-opencode`, and thin `ruvi-harness` UI plugin). |

---

## Far Future — Not Scheduled

Kept here so today's architecture leaves room for it; nothing is built yet.

| ID | Owned Scope | Depends On | Wave | High-Level Deliverable |
| :--- | :--- | :--- | :---: | :--- |
| `T9.1` | New non-modal input layer next to `ruvi-modal`, `ruvi` dispatch | `T7.5` | — | "Standard" (VS Code-like) editing mode, chosen in `config.toml`: edit with the mouse and common keys (arrows, Shift-select, Ctrl+C/V/Z/S) and no Vim modes. It produces the same editor actions as the Vim layer (see `docs/decisions/0011-vim-is-one-input-layer.md`). |
