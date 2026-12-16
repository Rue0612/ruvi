# Ruvi (`ruvi`) — Architecture Specification

## 1. Identity, Paths & Core Stack

- **Name & License:** **Ruvi** (`ruvi`), Rust **2024 edition**, dual-licensed **MIT / Apache-2.0**, `#![forbid(unsafe_code)]` workspace-wide, zero Lua, zero Vimscript.
- **Target Platforms:** Cross-platform compatibility across **Linux**, **macOS**, and **Windows**, with **Linux (CachyOS / Niri)** as the primary target/focus; Unix/Linux-specific syscalls, file modes (`0700`/`0600`), signals, sockets, and sandboxing must be cleanly gated behind `#[cfg(unix)]` / `#[cfg(target_os = "linux")]` with safe cross-platform fallbacks.
- **XDG Paths (via `etcetera`):**
  - Config: `~/.config/ruvi/` (`config.toml`, `themes/*.toml`, v1 `src/main.rs`)
  - Data: `~/.local/share/ruvi/` (`undo/`, `recovery/`, `state.bin`, `trusted_roots.toml`, `grammars/`, `servers/`, `plugins/`)
  - Lockfile: `~/.config/ruvi/packages.lock` (generated, cargo-style: exact commit or release + SHA-256 of every installed package, kept with the user's dotfiles)
  - Logs: `~/.local/state/ruvi/ruvi.log` (`tracing`, controlled by `RUVI_LOG`; never writes to `stderr` while TUI is active)
  - Runtime Socket: `$XDG_RUNTIME_DIR/ruvi/<pid>.sock` (fallback `/tmp/ruvi-<uid>/<pid>.sock`, `0700` dir created *before* bind + UID/mode verified)
- **Adopted Pure-Rust & Mature Crates (Zero Wheel-Reinventing):**
  - **Text / Diff / Unicode:** `ropey`, `regex`, `gix-imara-diff`, `compact_str`, `unicode-segmentation`, `unicode-width`
  - **Search / FS / Git:** `grep-searcher`, `grep-regex`, `ignore` (ripgrep), `gix` (pure-Rust reads/in-memory diffs; `Command::new("git")` for `.git/index` & `worktree add/remove`), `notify`, `tempfile`, `trash`, `ec4rs`, `etcetera`
  - **State / Clipboard / Sys:** `postcard`, `lz4_flex`, `arboard` (`wayland-data-control` on Linux, long-lived handle in `crates/ruvi/src/clipboard.rs`), `serde`, `toml`, `sha2`, `tracing`, `tracing-subscriber`, `rustix` (`#[cfg(unix)]`, `features = ["process"]` for safe `SIGTSTP`, `getuid()` & `setrlimit`)
  - **UI / Async / Syntax / Protocols:** `crossterm` (`features = ["use-dev-tty"]`), `tokio`, `tree-sitter` + `tree-sitter-loader` (no grammars in the binary: Neovim-style grammar packages in `$XDG_DATA_HOME/ruvi/grammars/<lang>/` with `grammar.toml`, `src/parser.c` compiled once with the system C compiler, and `queries/{highlights,folds,indents,injections}.scm`; loaded lazily per filetype, removable, `rust` installed by default; WASM grammars rejected for the same `wasmtime` reasons as §5), `lsp-types` (`features = ["proposed"]`), `reqwest` (`rustls`, package installer), `landlock` (`#[cfg(target_os = "linux")]`)

---

## 2. Five-Crate Workspace Architecture

A synchronous, headless core (`ruvi-core` + `ruvi-modal`) keeps editing deterministic (< 1 ms) and free of terminal or `tokio` dependencies; `tokio` async tasks run strictly at I/O edges inside `ruvi-protocols` and `ruvi`.

```mermaid
flowchart TD
    BIN["ruvi (Sync fn main, CLI, Config, Clipboard, Plugin Scheduler, Built-in Feature Modules)"]
    CORE["ruvi-core (Rope, Transactions+InputEdit, Extmarks, DisplayMap, Tree-sitter, Diff, Persist, Watcher, Review/Flow/Sandbox)"]
    MODAL["ruvi-modal (Vim Grammar, KeymapRegistry, Search/Ex, Oracle Harness)"]
    TUI["ruvi-tui (No Tokio | ui: Frontend, CellGrid, Anim | tui: crossterm, DEC 2026, Kitty)"]
    PROTO["ruvi-protocols (Shared Content-Length Codec: LSP, DAP, RPC, Plugin API v1, Tools)"]

    BIN --> CORE
    BIN --> MODAL
    BIN --> TUI
    BIN --> PROTO
    MODAL --> CORE
    TUI --> CORE
    PROTO --> CORE
```

| Crate | Modules & Responsibility |
| :--- | :--- |
| **`ruvi-core`** | `ropey::Rope` w/ O(1) `Rope::clone()`, atomic `Transaction`/`ChangeSet` (emitting `tree_sitter::InputEdit` deltas + `BufferVersion(u64)` + Insert undo grouping + `Transaction::invert()`), typed coords (`ByteIdx`, `CharIdx`, `Utf16Col`, `GraphemeIdx`, `DisplayCol`, `BufferRow`, `VisualRow`), `ExtmarkStore` (`Gravity::Left`/`Right`), **`DisplayMap`** (`BufferRow → Fold → Inlay → SoftWrap(breakindent) → VisualRow`), `EditorState` IDs (`BufferId`, `WindowId`, `TabId`, `FloatId`) & `RenderSnapshot`, `RegisterStore` + pure `Clipboard` trait, `gix-imara-diff`, feature-gated `treesitter` (lazy grammar-package registry, viewport-only `QueryCursor::{matches,captures}_with_options`, `ParseOptions::progress_callback` timeout guard (paused and resumed across frames), per-package `.scm` queries, Rue's colored `foldtext` covering all 9 `fold_summary_check.lua` cases + semantic-token provider interface + `MAX_CACHED_FOLDS = 256` + `ColorScheme`/`LspTokenUpdate` O(1) `by_row` invalidation), `QuickfixList`/`LocationList`, `tempfile` atomic saves (CRLF/BOM, non-UTF-8 read-only/lossy guard), `(dev, ino)` symlink dedup, binary/NUL & large-file guard (> 10 MB or > 10 KB line), `postcard`+`lz4_flex` `undofile`/`recovery`/`state.bin`, ignore-safe `notify` watcher (open files + `.git/HEAD`/`.git/index` only, 250 ms `autoread`), root detection, `ec4rs`, v1 `agent_stream` (non-destructive virtual-line projection keyed by `agent_id` + `BufferVersion(u64)`). |
| **`ruvi-modal`** | Composable Vim grammar (`[count]["reg]<op>[count]<motion\|textobj>`), `Normal`/`Insert`/`Visual(Char\|Line\|Block)`/`OperatorPending`/`Command`/`Select`, `gj`/`gk` soft-wrap motion, `KeymapRegistry` + typed `Action`/`CommandId` + custom operator hooks (`sa`/`sd`/`sr`, `go`/`goo`), layered scopes (`Popup > Buffer > Mode/FT > Global`), dot-repeat, macros `q`/`@`, marks, registers, Rust `regex` (`ignorecase`/`smartcase`), `:ex` + `inccommand=split`, `:confirm` (`[S]ave/[D]iscard/[C]ancel`), `:cq`, `RUVI_VIM_ORACLE=1` (always `nvim --headless --clean -u NONE`). |
| **`ruvi-tui`** | **Zero `tokio` dependency.** **`ui` module:** `Frontend` trait (future `ruvi-gui` target), zero-alloc `CellGrid` (`CompactString` + rare grapheme interning), rounded floats, transparent `tabline` (`<leader>bd/bo/tn/tc`, `[b`/`]b`), `anim.rs` interruptible 60–120 Hz animations (0% idle CPU: smooth scroll, `smear-cursor`, yank fade, jump pulse, float slide, tab indicator). **`tui` module:** `crossterm` (`use-dev-tty`) single-`Vec<u8>` flush, `Color::Reset` transparent bg, colored undercurls, DEC 2026, Kitty `CSI u`, Bracketed Paste (atomic commit bypassing `autopairs`), Focus Events, `EnableMouseCapture` (`mouse = "a"`), `listchars` (`» `/`·`/`␣`), C0/C1/BiDi escape sanitizer, panic hook & `rustix` `SIGTSTP`. |
| **`ruvi-protocols`** | Shared `Content-Length` byte-framing codec over `AsyncRead + AsyncWrite` (LSP stdio, TCP `codelldb --port`, JSON-RPC `ruvi.sock`, and the external plugin protocol `plugin`: JSON-RPC 2.0 over plugin stdio, `:help plugin-api` — `editor/*`, `editor/stream/*`, `tab/open`, `ui/*`, `ui/confirm`, `ui/flow/*`, `review/*`, `packages/*`): **`lsp`** (`lsp-types` `proposed`, Workspace Trust, `BufferVersion`, `$/cancelRequest`, `positionEncoding`, multi-server routing, semantic tokens, diagnostics, inlay hints, `CursorHold`); **`dap`** (lean custom `serde` `codelldb` schema in `dap/types.rs`, logpoints, breakpoints); **`rpc`** (`$XDG_RUNTIME_DIR/ruvi/<pid>.sock`, `SO_PEERCRED`, 8 MB cap, allowlist, `ruvi.info`, `ruvi rpc reload`, gated `debug.*`); **`mcp`** (superseded by decision 0007: the MCP bridge is the external plugin `ruvi-mcp`, not part of core); **`tools`** (Beta `:Tools`/`:CheckHealth` scanning `\$PATH` + `tools.extra_paths` incl. optional `~/.local/share/nvim/mason/bin`, 1-command native install hints — never inline `sudo pacman`; `codelldb` GitHub/AUR recipe; full Mason Registry in v1). |
| **`ruvi`** | Shared `file_index` engine (`ignore` walker honoring `.gitignore`, in-house fuzzy ranking; scanned lazily on first use) feeding two separate UIs: the file tree and the file picker (Rue, 2026-12-11). Sync `fn main()` (First-Frame-First boot < 15 ms before Tokio reactor boots) + `AppEvent` coalescing + `SIGCONT` raw-mode/Kitty/mouse re-arm & full `CellGrid` invalidation, CLI `\$EDITOR` (`file:line:col`, `+line`, `stdin` drained via `IsTerminal` + `/dev/tty`, non-TTY stdout error, `:cq`), `clipboard.rs` (long-lived lazy `arboard`), `help.rs` (`include_str!` embedded Markdown), 3-layer `config` + `themes/*.toml` (`inherits` + hot-reload) + `trusted_roots.toml`, `plugin` trait & lifecycle hooks, built-in feature modules `features/*` (core features compiled into the binary, not separate plugins: `file_tree.rs`, `picker.rs`, `which_key.rs`, `packages.rs`, `external_term.rs`, later `tools_ui.rs`, `dap.rs`, `agent_debug.rs`, `rust_workflow.rs`; the AI harness is not built in, see decisions 0008 and 0015), the LSP client's editor side in `lsp/*` (sync thread, diagnostics, navigation, rename and code actions), the host side of external plugins in `external_plugins/*` (`editor/*`, `editor/stream/*`, `tab/open`, `packages/*`, `ui/*`, `ui/confirm`, `ui/flow/*`, and `review/*`), `ruvi --sandbox-exec` safe self-re-exec trampoline (`landlock` RO+EXEC on plugin bin & dynamic linker `/lib`/`/usr/lib`/`/etc/ld.so.cache` + `rustix::process::setrlimit` + `CommandExt::exec()`; started inside bubblewrap `bwrap` when installed, decision 0009), `:WhySlow`/`:FlightRecorder`. |

---

## 3. Frozen Contracts, Security, Performance & Testing

### 3.1 Seven Architectural Contracts (1–6 Frozen Before Wave 1B/1C; 7 Frozen Before Wave 7A)
1. **Sync `fn main()` + `AppEvent`:** No `#[tokio::main]`; Frame 1 renders before Tokio spawns; `AppEvent` drains and coalesces bursts per frame with an idle-disarmed animation tick.
2. **`Transaction` & Safety Invariants:** Every buffer change carries `BufferVersion(u64)`, Insert-mode undo grouping, `Transaction::invert()` (including extmarks), `Transaction -> InputEdit` deltas, and non-UTF-8 read-only/lossy save protection.
3. **`EditorState` & `RenderSnapshot`:** Explicit `BufferId`, `WindowId`, `TabId`, `FloatId`, and viewport scroll state in `ruvi-core`, read immutably by `ruvi-tui`.
4. **`KeymapRegistry`, `Action` & `OperatorHook`:** Typed `Action`/`CommandId` + scope registry in `ruvi-modal` serving `which_key`, `<leader>sk`, `sa`/`sd`/`sr`, and `go`/`goo` without cyclic crate dependencies.
5. **`Plugin` Trait & Lifecycle Events:** Declarative lazy spec + hooks (`BufReadPost`, `BufWritePre/Post`, `InsertEnter/Leave`, `TextYankPost`, `CursorHold`, `LspAttach/Detach`, `LspTokenUpdate`, `ColorScheme`, `FileWillRename`), picker source registry, and `FileRenameHook`.
6. **OS Boundary Hygiene:** Create socket dir with `DirBuilderExt::mode(0o700)` *before* `UnixListener::bind()` (+ UID/`0o077` check on `/tmp/ruvi-<uid>/`); v1 sandboxing uses `ruvi --sandbox-exec` trampoline (zero `unsafe`), inside bubblewrap when installed (decision 0009).
7. **External Plugin API v1 — Streams, Interactive Review & Composable Flow Overlay (decisions 0001–0003, 0013, 0018):**
   - **Real-Time Text Streams (`editor/stream/{open,write,close}`):** Tracked via `ExtmarkStore`, coalesced at most once per frame (~16 ms), joined into one undo step, with `"cancel": true` removing all streamed text cleanly without stale-version failures.
   - **Interactive Multi-File Review (`review/{propose,focus,resolved}`):** Gated on dedicated `review` capability. One frontend-agnostic state drives both `side_by_side` and `inline` layouts; accepted hunks apply per file as one atomic undoable `Transaction` guarded by `BufferVersion(u64)` stale checks.
   - **Composable `ui/flow` Overlay (`ui/flow/{open,update,focus,close,action,closed}`):** One frontend-agnostic primitive covering linear tutorials and branching code/review maps (`mode: "step" | "map"`), code-as-button anchors, inline input actions, and layered filter/focus views (0018).
   - **Replaceable Home Screen (`home/show`, `ui/open` kind `home`, decision 0019):** After Frame 1, the plugin named by `home` in `config.toml` draws a centered, keyless home over the empty editor until a file is opened, the text changes or Insert starts; the shipped `config.toml` lists `ruvi-home` explicitly.
   - **Strict Capability & Path Confinement:** `editor/open` requires both `ui` + `project-read` and path bounds; `tab/open` honors `trusted_roots.toml` before starting LSP; `ui/confirm` prefixes titles with `Plugin <name>: `; `[[plugin.<name>.projects]]` lives only in `~/.config/ruvi/config.toml`.

### 3.2 Security & Performance Invariants
- **Security:** `#![forbid(unsafe_code)]`; pure-Rust `gix`/`rustls`; zero `sh -c` (`Command::new` only); `cargo deny`/`audit` in CI; `CellGrid` C0/C1/BiDi escape sanitizer; Workspace Trust Restricted Mode (`trusted_roots.toml`); `0700`/`0600` local data/socket perms; `SO_PEERCRED` + 8 MB cap + method allowlist; `debug.*` default-deny until session approval, distinguishing read-only `stackTrace`/`scopes`/`variables` from confirmed `dap.eval`; v1 Landlock + `PR_SET_NO_NEW_PRIVS` + `RLIMIT_*` + HTTPS/SHA-256 Zip-Slip-safe binary downloads.
- **Performance:** `--release` cold startup `< 15 ms` to Frame 1, enforced by the `release_cold_start` test (target: `< 5 ms`, a goal to work toward rather than a CI gate, so runner noise never fails a build) (`lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, deferred Tokio/`arboard`, viewport-bounded initial Tree-sitter parse); `< 4 ms` p99 key-to-frame (sync core, zero-alloc `CellGrid` + single `write_all` syscall, O(1) `Rope::clone()`, viewport `QueryCursor`); `0.0%` idle CPU; `:WhySlow` / `:FlightRecorder`.
- **Testing:** `RUVI_VIM_ORACLE=1` (`nvim --headless --clean -u NONE`), `proptest` (`Transaction`/extmarks/`foldtext`), golden `CellGrid` snapshots, mock LSP/DAP/MCP/AgentStream tests.

---

## 4. Rue's Baked-In Config & Feature Parity

- **Options:** `leader`/`localleader = <Space>`, `have_nerd_font = true`, `number = true`, `relativenumber = false`, `mouse = "a"`, `showmode = false`, `clipboard = "unnamedplus"`, `wrap = true`, `breakindent = true` (toggle `<leader>uw`), `undofile = true`, `ignorecase = true`, `smartcase = true`, `signcolumn = "yes"`, `updatetime = 250`, `timeoutlen = 300`, `splitright = true`, `splitbelow = true`, `list = true` (`tab: "» ", trail: "·", nbsp: "␣"`), `foldlevel = 99`, `foldlevelstart = 99`, `fold` fillchar = `' '`, Rue's colored Tree-sitter/LSP `foldtext`, `inccommand = "split"`, `cursorline = true`, `scrolloff = 10`, `confirm = true`, `autoread = true`.
- **Theme & Diagnostics:** `catppuccin-mocha` (`transparent_background = true`), custom `~/.config/ruvi/themes/*.toml` (`inherits`, `<leader>sT` live preview, hot-reload). Diagnostics: `update_in_insert = false`, `severity_sort = true`, rounded float (`source = "if_many"`), `virtual_text = true`, colored undercurl `>= WARN`, `[d`/`]d` auto-float, `<leader>q` diagnostic `LocationList`.
- **`which-key` Groups (`delay = 0ms`, Nerd Font, classic bottom panel):** `<leader>s` [S]earch (`n,v`), `<leader>t` [T]erminal, `<leader>o` [O]pencode (v1 plugin), `<leader>a` [A]ntigravity (v1 plugin, `n,x`), `<leader>u` [U]I toggle, `<leader>h` Git [H]unk (`n,v`), `gr` LSP Actions (`n`). `<leader>g` / `<leader>d` get groups once Ruvi binds keys under them.

| Category | Keymaps | Action |
| :--- | :--- | :--- |
| **Core / Colemak** | `<Esc>` / `<C-Arrows>` / `<leader>z,Z,O` / `<leader>q` / `<leader>uw` / `<leader>tt` | Clear hlsearch / Split focus / Folds / Diag loclist / Wrap toggle / External Alacritty (`%:p:h`, no PTY in Beta) |
| **Statusline / Tabs / Buffers** | `<leader><leader>` / `:bn` `:bp` `:bd` / `gt` `gT` `:tabnew` `:tabclose` | Built-in statusline in Rue's mini.statusline layout (per-mode colors, `LINE:COL`) / buffer picker (no bufferline) / Neovim-style tabline only with 2+ tabs |
| **Snacks Picker** | `<leader>sf,sg,sw(n,v),sh,sk,sc,ss,sd,sr,s.,sT,sn,<leader>,/,s/` | Ripgrep + in-house fuzzy ranker, embedded `:help`, live themes (`sT`), `git_status` picker, `ui_select`, auto-wrap `ui_input` (max 60x10) |
| **File Manager** | `\` (`\` close, `a/r/d/c/x/p/y/H//`) & `ruvi <dir>` | Built-in floating CRUD tree (`trash`, LSP `willRenameFiles`); `file_tree = false` in TOML turns it off |
| **Editing Kit** | `va)`/`yinq`, `sa/sd/sr` (keeps core `s`), autopairs, `ibl`, `todo-comments` | `mini.ai` (`n_lines=500`), `mini.surround`, `guess-indent`, `signs=false`, `TextYankPost` fade |
| **LSP** | `K` / `grd,grr,gri,grt,grD,grn,gra(n,x),gO,gW,<leader>uh` | Markdown hover / Picker nav, rename, code action, symbols, inlay hints (`rust_analyzer`, `clangd`, `jsonls`, `taplo`, `lua_ls`) |
| **Git & Worktrees** | `]c` `[c`, `<leader>hs,hr(n,v),hS,hu,hR,hp,hb,hd,hD,ub,uD`, `<leader>gb,gw` | `gitsigns` (`gix` + `git` index stage), `scrollbind` `<leader>hd/hD` + diff `]c/[c`, in-memory Multi-Branch/Worktree Inspector |
| **Completion / Format** | `Tab` / `<S-Tab>` / `<C-y>` / `<C-Space>` / `<leader>f(n,v)` | `blink.cmp` (`super-tab`, `Select` snippet tabstops, signature help) / `conform` (`500ms`, `fallback`, `:ConformInfo`, C/C++ save off) + `markdownlint` (`modifiable` only) |
| **DAP & Agent Debug** | `<F5>,<leader>dd,dr` / `<F1>–<F3>,<F7>` / `<leader>b,B,dl,dp` / `K` | Zero-config Cargo launch, **Re-run last debug (`<leader>dr`)**, Inline Virtual Values, Logpoints, variable tree (`K`), `<F7>`, `ruvi mcp` + `<leader>dp` |
| **AI Ecosystem (External Plugins, decisions 0007, 0008, 0012, 0015–0017)** | Plugin-defined commands & keys (`:help plugin-api`, `docs/harness-architecture.md`) | Two official `[plugin.<name>]` entries: **`ruvi-mcp`** (MCP bridge) and **`ruvi-harness`** (thin UI plugin connected to user supervisor daemon **`ruvi-harnessd`** + standalone **`collective`** crate, zero-trust 3-zone `bwrap`+Landlock sandboxing, native ACP + out-of-tree `ruvi-harness-driver` drivers such as `ruvi-antigravity`/`ruvi-claude`/`ruvi-opencode`, portable `TaskCapsule` + shared caches, `review/*` & `ui/flow/*`). |

---

## 5. Brief Decision Log

New decisions go in `docs/decisions/` (one file per decision, see its `README.md`); the entries below predate it and stay here.

- **Why built from scratch (vs. Nevi / Duat / Helix / Zed / Lapce / Xi-Editor):** No existing editor combines a decoupled 5-crate Rust TUI, `#![forbid(unsafe_code)]`, full Vim grammar validated against `nvim --headless`, and Rue's workflow. Adopted Nevi's headless oracle & `:WhySlow`, Helix/Zed's atomic `Transaction` + `DisplayMap` + UTF-16 safety, Neovim's `ExtmarkStore` + keymap scopes, and Xi-Editor's sync-core without CRDTs.
- **Why Rust RPC + Landlock over WASM for v1:** Avoids `wasmtime`/Cranelift binary bloat (+20–30 MB), `wasm32-wasip2` crate incompatibilities (`tokio`/`git2`/threads), and WIT UI/async friction reported by Helix, Zed, Lapce, and Zellij.
- **Every color comes from the theme (Rue, 2026-12-11):** No UI code picks a color. Every color the editor draws is a named field of `UiTheme` that a theme file (`themes/*.toml`, `inherits`) can override; the built-in `catppuccin-mocha` theme holds the only default values (`UiTheme::catppuccin_mocha_transparent`, `SyntaxPalette::catppuccin_mocha`, `FileIconPalette::catppuccin_mocha`, and the opaque-background swaps in `theme.rs`). New UI elements add a new theme key instead of a literal; `crates/ruvi/tests/theme_colors_only.rs` fails on any other `Color::Rgb` / `Color::Indexed` literal.
- **Core vs. plugins (Rue, 2026-12-11):** What every IDE user needs is core, in this repository and binary (file tree, which-key, statusline, tabline, picker, LSP + server installer, DAP, git, editing kit, grammar packages), configured via TOML. In Neovim these are plugins only for historical reasons. Real plugins are reserved for optional or external integrations, which run out of process over RPC (below).
- **Why AI integrations are v1 external RPC plugins (not baked into Beta):** Keeps the core binary free of HTTP/SSE/provider churn and protects the `< 15 ms` cold-start budget, while `ruvi-core` + `ruvi-protocols` expose the provider-agnostic `agent_stream` primitives (Contract 7) so any agent plugin gets live virtual-line streaming, instant cancellation, and atomic rollback for free.
- **Plugin protocol is JSON-RPC over stdio, not MessagePack (Rue, 2026-12-12, see `docs/decisions/0001-plugin-wire-format-json.md`):** External plugins speak JSON-RPC 2.0 on stdin/stdout with the same `Content-Length` framing as LSP (`ruvi-protocols::plugin`, `:help plugin-api`). It reuses the LSP codec, needs no new crate (`rmp-serde` dropped), and can be written in any language with a JSON library. Plugins are secure by default: a plugin may use a `Capability` only when its `ruvi-plugin.toml` requests it and the user lists it in `allow`; it starts lazily on its commands, keys, filetypes or events; it draws only declarative views whose styles map to theme keys.
