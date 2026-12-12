# Plugin API (writing an external plugin)

Everything every editor user needs is built into Ruvi. External plugins are
for optional integrations (an AI harness, a nicer package store, ...). A
plugin is a **separate program**, written in any language, that Ruvi starts
when it is first needed and talks to over **JSON-RPC 2.0 on stdin/stdout**,
framed with `Content-Length` headers exactly like LSP. Its stderr goes to
Ruvi's log (`~/.local/state/ruvi/ruvi.log`).

> Status: this page is the protocol specification (version 1). Installing
> plugins (`:help packages`) and running them work today: Ruvi starts,
> restarts and stops plugins as described under "Running plugins" below. The
> views and commands (`ui/*`, `command/register`) work too. Editor access
> (`editor/*`) and the package bridge (`packages/*`) arrive in the next
> releases; until then Ruvi answers those calls with error `-32803` ("not
> available in this version of Ruvi yet").
> The Linux sandbox arrives later too, so allow only plugins you trust.

## Install and allow a plugin

```toml
[[plugin]]
name    = "store"
url     = "https://github.com/someone/ruvi-store"
version = "0.1"
allow   = ["ui", "packages-read", "packages-write"]
```

`allow` lists the capabilities you grant. A plugin gets a capability only if
its manifest **requests** it **and** you **allow** it. The default is
`allow = []`: the plugin can do nothing. Ruvi tells you when a plugin asks for
something you have not allowed.

## Capabilities

- `ui` — open windows and panels, show messages, add commands and keys
- `editor-read` — read your buffers, cursor and mode, and see editor events
- `editor-write` — change the text of your buffers (each change can be undone)
- `packages-read` — list grammars, language servers and plugins
- `packages-write` — install, update, remove and roll back packages. Ruvi
  still asks you before removing anything and before any change to a plugin.
- `network` — connect to the network
- `project-read` — read files in the project
- `project-write` — create and change files in the project
- `exec` — start other programs

The first five are checked by Ruvi on every call. The last four are enforced
by the operating system: on Linux each plugin runs under Landlock with only
its own directory readable, its data directory writable, and nothing else
unless granted. On other systems those four cannot be enforced yet; Ruvi says
so when you allow them.

## `ruvi-plugin.toml`

Every plugin repository has this file at its root:

```toml
[plugin]
name        = "store"           # must match the [[plugin]] name
version     = "0.1.0"
protocol    = 1                 # protocol version, see below
description = "A friendlier package store"

[run]
command = ["target/release/ruvi-store"]          # no shell, ever
build   = ["cargo", "build", "--release", "--locked"]

[activation]
commands = [{ name = "Store", desc = "Open the package store" }]
keys     = [{ mode = "n", lhs = "<leader>ps", command = "Store", desc = "Package store" }]
filetypes = []
events    = []
startup   = false

[permissions]
request = ["ui", "packages-read", "packages-write"]
```

- `run.command` is the program and its arguments. A first element with a `/`
  is a path inside the plugin (`bin/main.py`); without one it is looked up in
  `$PATH` (`python3`, `node`). Absolute paths and `..` are refused.
- `run.build` (optional) runs once after install and after each update, in
  the plugin's source directory, inside the same sandbox.
- **Lazy start.** The plugin starts on the first of: one of its `commands`
  is run (or its key pressed), a buffer of one of its `filetypes` opens, or
  one of its `events` fires. `startup = true` starts it right after the first
  frame, for plugins that watch something outside Ruvi. A plugin never delays
  startup.
- `commands` start with an uppercase letter and use only letters and digits
  (`Store`, `OpencodeAsk`), so they never shadow a built-in command.
- `keys` are defaults: `mode` is `n`, `x` or `i`, and `command` must be one of
  the plugin's `commands`. You can rebind them in `config.toml` like any key
  (see "Rebinding plugin keys").
- `events` are `BufReadPost`, `BufWritePost`, `InsertEnter`, `InsertLeave`,
  `TextYankPost`, `CursorHold`, `ColorScheme` and `FileDidRename`.

## Protocol

Messages are JSON-RPC 2.0 objects, each sent as
`Content-Length: <bytes>\r\n\r\n<json>`. Batches are not used. Lines and
columns are 0-based, and a column counts Unicode characters (not bytes or
UTF-16 units). Messages larger than `plugins.max_message_len` (8 MiB) end the
connection.

### Performance

The encoding is plain JSON; speed comes from sending little:

- Ask only for what you need: `editor/text` with `lines`, not the whole
  buffer. With `project-read`, read files from disk instead of through Ruvi.
- Change text with `editor/edit` ranges, never by resending the buffer.
- When streaming generated text (for example from an AI model), send at most
  one update per frame (about 16 ms). Ruvi redraws at most once per frame, so
  smaller batches only cost CPU.
- Write each header and body in one call, and use a fast JSON library.
- A message must stay under `plugins.max_message_len` (8 MiB).

### Life cycle

1. Ruvi → `initialize` (request):
   `{ "protocolVersion": 1, "ruviVersion": "0.1.0", "name": "store",
   "granted": ["ui", "packages-read"], "dataDir": "...", "root": "..." }`.
   `dataDir` is a directory the plugin owns. Answer
   `{ "protocolVersion": 1, "subscribe": ["BufWritePost"] }`; Ruvi stops a
   plugin that answers with another version.
2. Ruvi → `initialized` (notification). From now on the plugin may call Ruvi.
3. Ruvi → `shutdown` (request), then `exit` (notification) when Ruvi quits or
   the plugin is disabled. A plugin that does not exit soon after is killed.

A plugin that crashes is restarted on its next use. One that keeps crashing
is quarantined (see "Running plugins").

## Running plugins

Ruvi starts nothing at startup. An installed plugin (listed in `[[plugin]]`
and fetched by `ruvi --sync`) is started the first time it is needed:

- you run one of its commands (`:Store`) or press one of its keys;
- you open a file of one of its `activation.filetypes`;
- one of its `activation.events` happens (it receives that event);
- or, with `activation.startup = true`, right after the first screen is drawn.

The commands in `activation.commands` become Ex commands (`:Store args`; what
follows the name is sent as `args`; a `:'<,'>` range is not sent yet). A name
that is already a built-in command is refused with a message. The keys in
`activation.keys` are bound in the modes they name (`n`, `x`, `i`) and show in
which-key with their `desc`. A plugin never runs through a shell: Ruvi runs
`run.command` directly in the plugin's source directory. The plugin owns a
separate `dataDir` (`~/.local/share/ruvi/plugin-data/<name>`) that survives
updates.

Ruvi checks every call a plugin makes: an unknown method fails with
`-32601`, and a method that needs a capability the plugin was not granted
fails with `-32010` (`:help plugin-api` lists which). Calls that are allowed
reach the editor on its own thread, so a slow plugin never freezes typing.
Plugins that were asked for permissions the `allow` list does not include get
one message, the first time they start, naming what to add.

**Crashes.** A plugin that ends without being asked to, or fails to start
(wrong protocol version, no answer to `initialize`, bad command), has
crashed. Its next use after a short wait starts it again; using it sooner
shows "try again in Ns". The wait is `plugins.backoff_ms` after the first
crash and doubles with every further one up to `plugins.backoff_max_ms`. More
than `plugins.max_restarts` crashes inside `plugins.restart_window_ms`
quarantines the plugin: it is not started again until you restart Ruvi.

**Stopping.** When Ruvi quits it sends `shutdown` and `exit` to every running
plugin and kills the ones that do not exit within
`plugins.shutdown_timeout_ms`.

Every limit is an option under `[plugins]` in `config.toml`
(`:help plugins.max_restarts`, ...):

```toml
[plugins]
max_restarts = 3             # crashes allowed inside the window
restart_window_ms = 60000
backoff_ms = 500             # wait after the first crash; doubles each time
backoff_max_ms = 30000
startup_timeout_ms = 10000   # time to answer `initialize`
shutdown_timeout_ms = 2000   # time to answer `shutdown` before the kill
request_timeout_ms = 30000   # time to finish a command or answer a call
max_message_len = 8388608    # largest message accepted, in bytes
view_float_width = 60        # default size of a plugin window, in percent
view_float_height = 70
view_panel_width = 40        # default size of a plugin panel, in percent
view_panel_height = 40
```

### Rebinding plugin keys

Every command of a plugin has the id `plugin.<name>.<Command>`, and its
default keys are bound before your `[keymaps]` are read, so you can move,
add or disable them like the keys of any other feature:

```toml
[keymaps.normal]
"<leader>ps" = false                        # turn the plugin's default key off
"<leader>pp" = "plugin.store.Store"         # use another key
"<leader>pr" = ":StoreRefresh"              # a command the plugin registered while running
```

`:help keymaps` lists the effective keys. Only the commands in the manifest
can be named by id; a command added with `command/register` is an ordinary
Ex command, so bind it with `":Name"`.

### Ruvi → plugin

- `command/run` (request) `{ "name": "Store", "args": "", "range": { "start": 0, "end": 9 } }`.
  Answer `null`; an error answer is shown to you.
- `editor/event` (notification) `{ "event": "BufWritePost", "buffer": 1, "path": "..." }`
  (`oldPath` too for `FileDidRename`).
- `ui/key` (notification) `{ "view": 3, "action": "install", "line": 4 }`.
  Sent when the user presses one of the view's `keys` (`line` only for a
  `list` view). A plugin that is not running misses it; Ruvi never starts a
  plugin for a key.
- `ui/closed` (notification) `{ "view": 3 }`. Sent when the user closes the
  view with `q` or `<Esc>`, not when the plugin closes it itself.

### Plugin → Ruvi

| Method | Needs | Params → result |
| :--- | :--- | :--- |
| `log` (notification) | — | `{ "message", "level" }` |
| `ui/notify` | `ui` | `{ "message", "level": "info"\|"warn"\|"error" }` → `null`. Shown on the command line as `<plugin>: <message>`. |
| `ui/open` | `ui` | a view → `{ "view": id }` |
| `ui/update` | `ui` | `{ "view": id, ...view }` → `null` |
| `ui/close` | `ui` | `{ "view": id }` → `null` |
| `command/register` | `ui` | `{ "name", "desc" }` → `null`. Adds `:Name` while the plugin runs; the rules for names are the manifest's, and a name that is a built-in command fails with `-32803`. Registering a name twice is harmless. |
| `editor/state` | `editor-read` | → `{ "cwd", "mode", "active", "cursor", "selection"?, "buffers": [{ "buffer", "path"?, "filetype"?, "version", "modified" }] }` |
| `editor/text` | `editor-read` | `{ "buffer", "lines"?: { "start", "end" } }` → `{ "text", "version" }` |
| `editor/subscribe` | `editor-read` | `{ "events": [...] }` → `null` |
| `editor/edit` | `editor-write` | `{ "buffer", "version", "edits": [{ "start", "end", "text" }] }` → `{ "version" }` |
| `packages/list` | `packages-read` | → `{ "packages": [{ "kind", "name", "status", "installed"?, "wanted"? }] }` |
| `packages/run` | `packages-write` | `{ "op": "install"\|"update"\|"remove"\|"rollback", "kind": "grammar"\|"server"\|"plugin", "names": [...] }` → `{ "changes": [{ "name", "ok", "message" }] }` |

- A call without the capability fails with error code `-32010`
  (permission denied); an unknown method with `-32601`.
- `editor/edit` applies all edits as **one undoable change**. They refer to
  the buffer at `version`; if you typed since, nothing is applied and the
  call fails with `-32011` (stale version): read the text again and retry.
- `packages/run` runs in the background through the same package manager as
  `:Packages`, and answers when the job ends.

### Views

A view is a float or panel that Ruvi draws for the plugin. The plugin
describes **what** to show; Ruvi draws it with the **theme's colors**, so a
plugin never picks a color.

```json
{
  "kind": "float",
  "title": "Store",
  "width": 60,
  "height": 70,
  "list": true,
  "lines": [
    [{ "text": "rust", "style": "accent" }, { "text": "  installed", "style": "ok" }],
    [{ "text": "taplo", "style": "accent" }, { "text": "  available", "style": "muted" }]
  ],
  "keys": [
    { "key": "i", "action": "install", "desc": "install" },
    { "key": "X", "action": "remove", "desc": "remove" }
  ]
}
```

- `kind`: `float` (centered, rounded border), `panel-right` or `panel-bottom`.
- `width`/`height`: percent of the screen; omitted means Ruvi's default for
  that kind of view.
- `style`: `normal`, `title`, `muted`, `accent`, `key`, `ok`, `warn`,
  `error` or `info`. Each maps to a key of the active theme. Colors such as
  `"#ff0000"` are refused.
- `list: true` gives the view a cursor line; `ui/key` then carries `line`.
- Ruvi handles scrolling (`j`/`k`, arrows, `<C-d>`/`<C-u>`, `g`/`G`, the
  mouse wheel) and `q`/`<Esc>` (close; a plugin cannot take these two). It
  shows the `keys` and `q close` as a legend on the last row. Control
  characters in `text` are shown escaped. A key is one key in Vim notation
  (`i`, `<CR>`, `<C-r>`); a sequence such as `gg` is refused.
- The newest view has the keyboard until it is closed. Panels are drawn over
  the editor, they do not shrink it.
- `ui/update` replaces everything in the view; the cursor line stays where it
  was when it still exists. Views are also closed when their plugin stops.
- Limits: at most 8 views per plugin and 10,000 lines per view. A bad view
  (unknown style, a color, a size outside 1-100, a key that is not one key)
  fails with `-32602` and nothing opens.
- Default sizes are `plugins.view_float_width` and friends (see above); the
  colors are the theme's `plugin_*_fg` keys (`:help theme`).

A "store" plugin, for example, opens a `list` view from `packages/list`,
and on `ui/key` with action `install` calls `packages/run` and then
`ui/update` with the new rows.
