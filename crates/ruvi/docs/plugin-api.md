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
> views and commands (`ui/*`, `command/register`), editor access
> (`editor/*`, see "Editor access" below), the package bridge
> (`packages/*`, see "Packages" below) and questions, flows and reviews
> (`ui/confirm`, `ui/flow/*`, `review/*`, see "Questions, flows and
> reviews" below) work too.
> On Linux every plugin runs in a sandbox (see "Sandbox" below). Elsewhere a
> plugin starts only with `allow_unsandboxed = true` (see "Without a sandbox"
> below); on Windows, Ruvi in WSL has the Linux sandbox.

## Install and allow a plugin

```toml
[plugin.store]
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
- `review` — propose file edits for you to review and accept or reject
- `network` — connect to the network
- `project-read` — read files in the project
- `project-write` — create and change files in the project
- `exec` — start other programs
- `listen-local` — listen on a local Unix socket in its data directory
- `git-write` — create worktrees and commits in the project's git
  repository; its hooks, config and everything else git runs code from
  stay read-only

The first six are checked by Ruvi on every call. The last six are enforced
by the operating system: on Linux each plugin runs under Landlock (and
inside bubblewrap when it is installed) with only its own directory
readable, its data directory writable, and nothing else unless granted (see
"Sandbox" below). On other systems those six cannot be
enforced yet.

## `ruvi-plugin.toml`

Every plugin repository has this file at its root:

```toml
[plugin]
name        = "store"           # must match the [plugin.<name>] name
version     = "0.1.0"
protocol    = 1                 # protocol version, see below
description = "A friendlier package store"

[run]
command = ["target/release/ruvi-store"]          # no shell, ever

[release]                                         # prebuilt, see below
assets = { x86_64-linux  = "ruvi-store-x86_64-linux",
           aarch64-linux = "ruvi-store-aarch64-linux",
           aarch64-macos = "ruvi-store-aarch64-macos" }

[activation]
commands = [{ name = "Store", desc = "Open the package store" }]
keys     = [{ mode = "n", lhs = "<leader>ys", command = "Store", desc = "Package store" }]
filetypes = []
events    = []
startup   = false

[permissions]
request = ["ui", "packages-read", "packages-write"]
```

- `run.command` is the program and its arguments. A first element with a `/`
  is a path inside the plugin (`bin/main.py`); without one it is looked up in
  `$PATH` (`python3`, `node`). Absolute paths and `..` are refused.
- `[release]` (optional) says the plugin ships a **prebuilt executable**
  for each platform, so nobody builds it on install (see "Publishing a
  plugin" below). Ruvi downloads the one for your platform and puts it at
  the path `run.command` names. A plugin in an interpreted language (a
  Python or shell script) has no `[release]`: its source is all it needs.
- **Lazy start.** The plugin starts on the first of: one of its `commands`
  is run (or its key pressed), a buffer of one of its `filetypes` opens, or
  one of its `events` fires. `startup = true` starts it right after the first
  frame, for plugins that watch something outside Ruvi. A plugin never delays
  startup.
- `commands` start with an uppercase letter and use only letters and digits
  (`Store`, `OpencodeAsk`), so they never shadow a built-in command. A
  command may also list `args` and set `complete = true` to have its
  arguments completed (see "Completing command arguments").
- `keys` are defaults: `mode` is `n`, `x` or `i`, and `command` must be one of
  the plugin's `commands`. You can rebind them in `config.toml` like any key
  (see "Rebinding plugin keys").
- `events` are `BufReadPost`, `BufWritePost`, `InsertEnter`, `InsertLeave`,
  `TextYankPost`, `CursorHold`, `ColorScheme`, `FileDidRename`,
  `TextChanged`, `CursorMoved` and `ModeChanged` (see "Editor access").

### Publishing a plugin (`plugin-release`)

Ruvi never builds a plugin: building runs the plugin's build scripts and
macros on the user's machine, and needs a compiler there. A compiled plugin
publishes its executables instead, the way language servers do (decision
0014):

1. Tag each release `v1.2.3` (or `1.2.3`); `[plugin.<name>] version` resolves
   against these tags.
2. Attach to the GitHub release of that tag one executable per platform,
   named as in `[release] assets`, and a file `SHA256SUMS` listing their
   SHA-256 the way `sha256sum` prints them (`<hex>  <file name>`). An asset
   whose name ends in `.gz` is a gzip-compressed executable; any other asset
   is the executable itself.
3. Platform names are `<arch>-<os>` as Rust spells them: `x86_64-linux`,
   `aarch64-linux`, `x86_64-macos`, `aarch64-macos`, `x86_64-windows`.

On install Ruvi fetches the source at the release's commit (for
`ruvi-plugin.toml` and any files the plugin reads), downloads the asset for
the user's platform from
`https://github.com/<owner>/<repo>/releases/download/<tag>/<asset>`, checks
its SHA-256 and places it at `run.command`'s path, which must be free in the
repository. The hash is checked against `packages.lock` when the lock
already has one for that release and platform, and otherwise against the
release's `SHA256SUMS`, then recorded in the lock: an asset replaced after it
was locked is refused. On a platform the plugin does not publish, the
install fails and says which platforms it has; a `[release]` plugin hosted
outside GitHub cannot be installed.

**While you develop a plugin**, pin your unreleased commit with `rev`
instead of `version`. A `rev` has no release, so Ruvi installs only the
source; build it yourself there (`cargo build --release` inside
`~/.local/share/ruvi/plugins/<name>/source/`, again after each change of
`rev`). Users install releases and never need a compiler.

### Sidecars (`plugin-sidecars`)

A plugin can let users download helper programs, such as an agent driver,
by listing them in its config. Name the config key that holds them in
`ruvi-plugin.toml`:

```toml
[sidecars]
config = "agents"
```

Then every table under `[plugin.<name>.config.agents]` that has a `url` is
a sidecar, and needs a `version` requirement (a `rev` is refused: a sidecar
always comes from a release). Its repository has a `ruvi-sidecar.toml` at
the root:

```toml
[sidecar]
executable = "my-driver"          # file name, placed in bin/

[release]                         # same rules as a plugin's [release]
assets = { x86_64-linux = "my-driver-x86_64-linux" }
```

Other tables in that file are for the plugin, and Ruvi ignores them. The
release is published like a plugin's ("Publishing a plugin" above). Ruvi
installs it right after the plugin, with the same checksum and lock rules,
at `~/.local/share/ruvi/plugin-sidecars/<plugin>/<name>/`: `bin/<executable>`,
the source at the release commit in `source/`, and `installed.toml` with
the `url`, `version` and `rev` it installed. Ruvi never runs a sidecar; the
plugin reads `installed.toml` and runs the executable itself (decision
0025). Per-project overrides never add sidecars.

## Protocol

Messages are JSON-RPC 2.0 objects, each sent as
`Content-Length: <bytes>\r\n\r\n<json>`. Batches are not used. Lines and
columns are 0-based, and a column counts Unicode characters (not bytes or
UTF-16 units). Messages larger than `plugin_host.max_message_len` (8 MiB) end the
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
- A message must stay under `plugin_host.max_message_len` (8 MiB).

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

## Sandbox

On Linux Ruvi starts every plugin through `ruvi --sandbox-exec`, which locks
the plugin in with [Landlock](https://docs.kernel.org/userspace-api/landlock.html)
before it runs. When [bubblewrap](https://github.com/containers/bubblewrap)
(`bwrap`) is on your `$PATH`, Ruvi also runs that trampoline inside it, which
closes what Landlock cannot (Unix sockets, UDP, `.git`; see the table). The
rules are inherited by everything the plugin starts and cannot be lifted.
What a plugin may touch:

| What | Without grants | Grant that opens more |
| --- | --- | --- |
| System files (`/usr`, `/lib`, `/etc`, `/opt`, `/nix/store`) | read | — |
| Its source directory | read and run | — |
| Its data directory (`dataDir`) | read and write | — |
| Temporary files | `$TMPDIR` = `dataDir/.ruvi-tmp`; `/tmp` is closed | — |
| The project (`root`) | nothing | `project-read` (read), `project-write` (read and write) |
| The project's `.git` | nothing | `project-read` (read); with bubblewrap it stays read-only even with `project-write` |
| The project's git repository (`.git`, or the main repository's when the project is a linked worktree) | nothing | `git-write`: read it, and write only `objects`, `refs`, `logs`, `worktrees` and `reftable`. The rest (`config`, `hooks`, `commondir`, `modules`...) stays read-only, and so do the `worktrees` entries of your own linked worktrees (with bubblewrap; see below) |
| Unix sockets in its data directory | cannot create | `listen-local` (a program outside the sandbox can connect to them) |
| Your home directory and everything else | nothing | — |
| Other programs | only its own program (and its `#!` interpreter) | `exec`: system programs, every directory on `$PATH`, `~/.rustup`, and `bin`, `registry` and `git` in `~/.cargo` (not its `config.toml` or `credentials.toml`, which can hold tokens) |
| TCP connections and listening | blocked | `network` |
| UDP (DNS, anything else) | blocked with bubblewrap | `network` |
| Unix sockets outside its directories (D-Bus session bus, ssh agent, Wayland, X11) | blocked with bubblewrap | — |
| Signals to processes outside the sandbox | blocked | — |

Also: the plugin can never gain privileges (`no_new_privs`, so `sudo` and
setuid programs do not work), it sees only its own `/proc` entry (not the
environment of your other programs), and it cannot write core dumps. With
bubblewrap it also has its own process, IPC and network namespaces: files
and sockets outside its rules do not exist for it, it cannot see your
other processes, and it dies with Ruvi. bubblewrap 0.8 or newer also stops it
from creating user namespaces, so a program that brings its own sandbox
(another `bwrap`, Chromium) does not start inside a plugin.

- Your home directory (or one above it) is never the project, even with a
  `.git` in it: opened there, Ruvi gives plugins no project at all.
- A script plugin (`bin/main.py` starting with `#!/usr/bin/env python3`) may
  run its interpreter without `exec`. A shell script plugin that calls other
  programs (`sed`, `git`) needs `exec`.
- A plugin that runs `cargo` does not get your `~/.cargo/config.toml`. With
  bubblewrap cargo uses its defaults; without it, cargo stops with
  "Permission denied" if that file exists. Put settings the build needs in
  the project's `.cargo/config.toml`.
- **Install bubblewrap** with your system package manager (`pacman -S
  bubblewrap`, `apt install bubblewrap`, `dnf install bubblewrap`); Ruvi
  never installs it. Without it, Ruvi tells you the first time each plugin
  starts what stays open: Unix sockets always, UDP (and TCP on kernels
  older than 6.7) without `network`, `.git` with `project-write`, and with
  `git-write` the `.git/worktrees` entries of your own linked worktrees.
- bubblewrap needs unprivileged user namespaces. If your system forbids
  them (Ubuntu 24.04 does through AppArmor unless its `bwrap` profile is
  installed), plugins do not start and Ruvi shows bubblewrap's error; it
  never falls back to running without it once it is installed.
- `project-write` is close to "runs code as you": grant it only to a plugin
  you would let run programs as you. A plugin can change `build.rs`, scripts
  and editor settings in the project that run later, outside the sandbox.
  bubblewrap keeps the project's top-level `.git` read-only (hooks,
  `core.fsmonitor`), not nested repositories inside the project. Without
  bubblewrap `.git` is writable too: the git commands Ruvi runs itself
  never run hooks or a `core.fsmonitor` program, but the git you run does.
- `git-write` is what an agent harness needs: `git worktree add` (for
  example `git --git-dir=<root>/.git worktree add <dataDir>/<name>`),
  commits in its worktrees, `git worktree lock`, `unlock` and `remove`. Git
  reads code to run from many files in `.git`, so the grant opens only the
  directories that hold data, never `.git` itself: a plugin cannot plant a
  hook, change the config, or write `commondir` (which would move your
  repository to a directory with its own hooks). It can still create and
  move branches, so review what it commits before you merge it. It cannot
  delete a branch (git rewrites `.git/packed-refs` for that) or `git gc`;
  do those yourself. Ruvi creates `.git/worktrees` before the plugin
  starts, since the plugin cannot. Worktrees checked out in the plugin's
  data directory are its own; the `.git/worktrees` entries of your other
  linked worktrees stay read-only, which only bubblewrap can do. The
  worktrees the plugin makes are its own too: do not run git inside one
  yourself, since the plugin controls its config; review them in Ruvi.
- `listen-local` lets the plugin create Unix sockets in its data directory
  (mode `0700`), for example so a program outside the sandbox can talk to
  it. Without it, Landlock refuses to create a socket anywhere.
- The kernel decides how much it can enforce. Without Landlock at all (it is
  off in a few kernels; turn it on with the `lsm=landlock,...` boot option)
  the plugin runs with bubblewrap's isolation only, and Ruvi tells you so the
  first time it starts. Without bubblewrap either, it does not start (see
  "Without a sandbox" below).
- If the sandbox cannot be set up (bad rules, the `ruvi` binary not found,
  bubblewrap failing) the plugin does not start; it never falls back to
  running unsandboxed.
- A plugin gets only a few environment variables, never your API keys
  (see "Environment" below).

### Without a sandbox: `allow_unsandboxed`

Only Linux has the plugin sandbox today. Elsewhere a plugin runs as a normal
program: it can read and change everything you can, and reach the network. So
a plugin does **not start** there unless its `[plugin.<name>]` table allows it,
and Ruvi says so at startup:

```toml
[plugin.store]
url     = "https://github.com/someone/ruvi-store"
version = "0.1"
allow_unsandboxed = true   # default false; only read where there is no sandbox
```

With it, the plugin starts and Ruvi still tells you once that it runs without
a sandbox. This holds for:

- **macOS**, until it gets a sandbox (decision 0006).
- **Windows**. Under WSL, Ruvi is on Linux and has the sandbox.
- **Linux** whose kernel has no Landlock, unless bubblewrap is installed. On
  any other Linux the sandbox always applies and the key changes nothing.

## Environment

A plugin does **not** inherit Ruvi's environment, on every system and with or
without the sandbox. API keys, tokens (`GITHUB_TOKEN`, `ANTHROPIC_API_KEY`)
and the addresses of the D-Bus session bus and the ssh agent
(`DBUS_SESSION_BUS_ADDRESS`, `SSH_AUTH_SOCK`, `XDG_RUNTIME_DIR`) stay out.
A plugin gets only these, when Ruvi has them:

- Linux and macOS: `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LANGUAGE`,
  `LC_*`, `TERM`, `COLORTERM`, `TZ`, `TMPDIR`, `XDG_CONFIG_HOME`,
  `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`. In the sandbox
  `TMPDIR` is the plugin's own (see "Sandbox").
- Windows: `PATH`, `PATHEXT`, `SYSTEMROOT`, `SYSTEMDRIVE`, `WINDIR`,
  `COMSPEC`, `TEMP`, `TMP`, `USERNAME`, `USERPROFILE`, `APPDATA`,
  `LOCALAPPDATA`, `LANG`, `LC_*`, `TERM`, `COLORTERM`, `TZ`.

To give a plugin more, name the variables in its entry. Only the names go in
`config.toml`; the values come from the environment Ruvi was started in:

```toml
[plugin.assistant]
url     = "https://github.com/someone/ruvi-assistant"
version = "1"
allow   = ["ui", "editor-read", "network"]
env     = ["ANTHROPIC_API_KEY"]
```

A name is ASCII letters, digits and `_`, and does not start with a digit;
an entry with anything else is reported as a config problem. Pass a secret only to a
plugin you trust with it: with `network` it can send it anywhere.

## Running plugins

Ruvi starts nothing at startup. An installed plugin (listed in `[plugin.<name>]`
and fetched by `ruvi --sync`) is started the first time it is needed:

- you run one of its commands (`:Store`) or press one of its keys;
- you open a file of one of its `activation.filetypes`;
- one of its `activation.events` happens (it receives that event);
- or, with `activation.startup = true`, right after the first screen is drawn.

The commands in `activation.commands` become Ex commands (`plugin-commands`:
`:Store args`; what follows the name is sent as `args`; a `:'<,'>` range is not
sent yet). A name that is already a built-in command is refused with a message.
Plugin commands, including those added with `command/register`, show in the
`:` completion popup with their `desc` (`:help cmdline-completion`). The keys in
`activation.keys` are bound in the modes they name (`n`, `x`, `i`) and show in
which-key with their `desc`.

**Plugin keys never replace your keys** (`plugin-keys`). A plugin key is
bound only when the key is free in its mode; otherwise it is not bound and
Ruvi says why when it starts. A key is taken when:

- a key in effect now is the same, starts with it or is a start of it: a
  default key, a key from your `[keymaps]` (one you turned off with `false`
  too) or a key an earlier plugin took (plugins are bound in name order);
- it is a built-in Vim key or a start of one (`u`, `:`, `dd`, `d`, `g`,
  `<C-w>v`), or it starts with a one-key built-in that would then wait for
  `timeoutlen` (`xq`). `<leader>` keys are fine: the leader already waits;
- in Insert mode, it starts with a key that types or edits (`jk`, `<CR>`).

A Visual (`x`) key is bound in all three Visual modes or in none. Your
`[keymaps]` always win: to use a refused key anyway, or to move a plugin's
key, bind it yourself to the plugin's command (`plugin.<name>.<Command>`,
`:help keymaps`). A key you bind to the same command the plugin asks for is
not a conflict.

A plugin never runs through a shell: Ruvi runs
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
shows "try again in Ns". The wait is `plugin_host.backoff_ms` after the first
crash and doubles with every further one up to `plugin_host.backoff_max_ms`. More
than `plugin_host.max_restarts` crashes inside `plugin_host.restart_window_ms`
quarantines the plugin: it is not started again until you restart Ruvi.

**Stopping.** When Ruvi quits it sends `shutdown` and `exit` to every running
plugin and kills the ones that do not exit within
`plugin_host.shutdown_timeout_ms`.

Every limit is an option under `[plugin_host]` in `config.toml`
(`:help plugin_host.max_restarts`, ...):

```toml
[plugin_host]
max_restarts = 3             # crashes allowed inside the window
restart_window_ms = 60000
backoff_ms = 500             # wait after the first crash; doubles each time
backoff_max_ms = 30000
startup_timeout_ms = 10000   # time to answer `initialize`
shutdown_timeout_ms = 2000   # time to answer `shutdown` before the kill
request_timeout_ms = 30000   # time to finish a command or answer a call
long_request_timeout_ms = 600000  # time to answer `packages/run` (waits for you)
max_message_len = 8388608    # largest message accepted, in bytes
view_float_width = 60        # default size of a plugin window, in percent
view_float_height = 70
view_panel_width = 40        # default size of a plugin panel, in percent
view_panel_height = 40
```

### Completing command arguments (`plugin-completion`)

The `:` completion popup completes a plugin command's arguments from two
sources, shown together (first the manifest's, then the plugin's, without
duplicates) and ranked by what you type:

```toml
[activation]
commands = [{ name = "Harness", desc = "Agents", complete = true, args = [
  { name = "new",  desc = "Create an agent" },
  { name = "open", desc = "Open an agent's worktree" },
] }]
```

- `args` are the values of the **first** argument (subcommands, say), each
  one word with an optional `desc`. They show at once, even before the
  plugin started, and cost nothing (at most 256 per command).
- `complete = true` lets Ruvi ask the **running** plugin with
  `command/complete` for values only it knows (agent ids, branches), for
  any argument. Ruvi asks once per argument position while `:` is open
  (typing more of the same argument filters the answer it has), and again
  the next time you open `:`. It never starts a plugin to ask, never waits
  for the answer while you type (the values join the popup when they
  arrive), and gives up after 1 second.

`command/register` takes the same `args` and `complete`.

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
- `command/complete` (request) `{ "name": "Harness", "args": "open cl" }`, only
  for a command with `complete = true`, only while the plugin runs. `args` is
  what is typed after the name, up to the cursor, not trimmed; the argument
  being completed is the text after its last space (empty right after a
  space). Answer `{ "items": [{ "name": "claude-1", "desc": "running" }] }`
  with every value that argument can take: Ruvi filters and ranks them by
  what is typed and keeps the first 1000. An error or a late answer counts
  as no values (see "Completing command arguments").
- `editor/event` (notification) `{ "event": "BufWritePost", "buffer": 1, "path": "..." }`
  (`oldPath` too for `FileDidRename`; `version`, `cursor` or `mode` for the
  state events, see "Editor access").
- `ui/key` (notification) `{ "view": 3, "action": "install", "line": 4 }`.
  Sent when the user presses one of the view's `keys` (`line` only for a
  `list` view). A plugin that is not running misses it; Ruvi never starts a
  plugin for a key.
- `ui/closed` (notification) `{ "view": 3 }`. Sent when the user closes the
  view with `q` or `<Esc>`, not when the plugin closes it itself. For the
  home view (`{ "view": 0 }`), sent when the home goes away because the user
  started working (see "Home screen").
- `home/show` (notification) `{ "commands": [{ "name": "help", "desc": "Open the help" }] }`.
  Sent once after Frame 1 to the plugin that `home` names in `config.toml`,
  when Ruvi started without a file. The plugin may then open one `home` view
  (see "Home screen"). `commands` lists every command the user can type:
  the built-ins (each alias as its own entry, like `quit` and `q`), then the
  commands of the installed plugins, so a home can hint at `:Harness` only
  when that plugin is installed (decision 0024).
- `ui/flow/action` (notification) `{ "flow": 1, "node": "start", "action": "fix", "text"? }`.
  Sent when the user presses an action's key on the active node of a flow
  (`text` only for an action with `input: true`).
- `ui/flow/closed` (notification) `{ "flow": 1 }`. Sent when the user closes
  a flow with `q` or `<Esc>`.
- `ui/input/submit` (notification) `{ "input": 1, "text": "..." }`. Sent
  when the user presses `<CR>` in a docked input; lines are separated by
  `\n` (see "Chat screens").
- `ui/input/closed` (notification) `{ "input": 1 }`. Sent when a docked
  input goes away without the plugin closing it: its tab closed.
- `review/resolved` (notification) `{ "review": 1, "decision": "accepted"|"partial"|"rejected", "applied": [{ "path"?, "buffer"?, "version"?, "acceptedHunks", "rejectedHunks", "rejectionReasons"?: [{ "baseLine", "baseLines", "reason" }] }] }`.
  Sent when the user finishes or cancels a review. `rejectionReasons` holds
  why the user rejected hunks: `baseLine` is the hunk's first line (1-based)
  in the file before the change, `baseLines` how many lines it replaces
  (`0` when it only adds lines), `reason` the user's words (no control
  characters, at most 1000 characters). It is the user's message to the
  agent that proposed the change; it never starts a turn by itself.

### Plugin → Ruvi

| Method | Needs | Params → result |
| :--- | :--- | :--- |
| `log` (notification) | — | `{ "message", "level" }` |
| `ui/notify` | `ui` | `{ "message", "level": "info"\|"warn"\|"error" }` → `null`. Shown on the command line as `<plugin>: <message>`. |
| `ui/open` | `ui` | a view → `{ "view": id }` |
| `ui/update` | `ui` | `{ "view": id, ...view }` → `null` |
| `ui/close` | `ui` | `{ "view": id }` → `null` |
| `command/register` | `ui` | `{ "name", "desc", "args"?: [{ "name", "desc" }], "complete"? }` → `null`. Adds `:Name` while the plugin runs; the rules for names are the manifest's, and a name that is a built-in command fails with `-32803`. Registering a name twice is harmless. |
| `editor/state` | `editor-read` | → `{ "cwd", "mode", "active", "cursor", "selection"?, "buffers": [{ "buffer", "path"?, "filetype"?, "version", "modified" }] }` |
| `editor/text` | `editor-read` | `{ "buffer", "lines"?: { "start", "end" } }` → `{ "text", "version" }` |
| `editor/subscribe` | `editor-read` | `{ "events": [...] }` → `null` |
| `editor/edit` | `editor-write` | `{ "buffer", "version", "edits": [{ "start", "end", "text" }] }` → `{ "version" }` |
| `editor/stream/open` | `editor-write`, or `ui` in the plugin's transcript | `{ "buffer", "at": { "line", "col" } }` → `{ "stream" }` |
| `editor/stream/write` | `editor-write`, or `ui` in the plugin's transcript | `{ "stream", "text" }` → `null` |
| `editor/stream/close` | `editor-write`, or `ui` in the plugin's transcript | `{ "stream", "cancel"?: false }` → `null` |
| `editor/open` | `ui` + `project-read` | `{ "path", "line"?, "col"?, "target"?: "current"\|"tab"\|"split", "focus"?: true }` → `{ "buffer" }`. Only files in the project, the plugin's data directory or a tab the plugin opened. |
| `editor/diagnostics` | `editor-read` | `{ "buffer"? }` → `{ "diagnostics": [{ "buffer", "path"?, "line", "col", "endLine", "endCol", "severity", "source"?, "code"?, "message" }] }`. Without `buffer`, every buffer. |
| `tab/open` | `ui` | `{ "root", "title"?, "focus"?: true, "transcript"?: false, "chat"?: false }` → `{ "tab", "buffer"? }`. Opens a tab for `root`: the project, a directory in it, the plugin's data directory or, with `project-read` or `git-write`, a git worktree of the project. The tab closes when the plugin stops. With `"transcript": true` the tab shows a buffer the plugin owns, answered as `buffer`; with `"chat": true` it shows a chat the plugin fills with `chat/*` (see "Chat screens"). |
| `chat/append` | `ui` | `{ "tab", "blocks": [{ "id", "kind", "text" }] }` → `null`. Adds blocks at the end of the chat of a tab this plugin opened with `"chat": true`. All blocks or none: a repeated `id` or a text over 65536 characters fails the call. |
| `chat/write` | `ui` | `{ "tab", "block", "text" }` → `null`. Adds `text` at the end of a block, as an answer streams in. |
| `chat/update` | `ui` | `{ "tab", "block", "text" }` → `null`. Replaces a block's text, as when a review ends. |
| `ui/input/open` | `ui` | `{ "tab", "prompt"?, "placeholder"? }` → `{ "input" }`. Docks a text box at the bottom of a tab the plugin opened; one per tab (see "Chat screens"). |
| `ui/input/close` | `ui` | `{ "input" }` → `null` |
| `ui/confirm` | `ui` | `{ "title", "message", "choices": [{ "id", "label", "shortcut"? }], "cancelId"? }` → `{ "choice" }` |
| `ui/flow/open` | `ui` | a flow → `{ "flow": id }` |
| `ui/flow/update` | `ui` | `{ "flow", "title"?, "nodes"?, "edges"?, "upsertNodes"?, "upsertEdges"?, "removeNodes"?, "active"?, "mode"?, "filters"?, "activeFilter"? }` → `null` |
| `ui/flow/focus` | `ui` | `{ "flow", "node"?, "mode"? }` → `null` |
| `ui/flow/close` | `ui` | `{ "flow" }` → `null` |
| `review/propose` | `review` | `{ "title"?, "description"?, "layout"?: "side_by_side"\|"inline", "changes": [{ "path"? \| "buffer"?, "version"?, "edits": [...] }] }` → `{ "review": id }` |
| `review/focus` | `review` | `{ "review", "file"?, "hunk"?, "layout"?, "note"? }` → `null` |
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

- `kind`: `float` (centered, rounded border), `panel-right` or
  `panel-bottom`. `home` is the home screen, see "Home screen" below.
- `width`/`height`: percent of the screen; omitted means Ruvi's default for
  that kind of view.
- `style`: `normal`, `title`, `muted`, `accent`, `key`, `ok`, `warn`,
  `error`, `info`, `brand` or `brand-dark`. Each maps to a key of the active
  theme. Colors such as `"#ff0000"` are refused.
- `bg` (optional, on a span): a style whose theme color fills the span's
  background, for example `{ "text": "▀", "style": "brand", "bg": "brand-dark" }`
  draws a half-block with two colors. Without `bg`, the span uses the view's
  background.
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
- Default sizes are `plugin_host.view_float_width` and friends (see above); the
  colors are the theme's `plugin_*_fg` keys (`:help theme`).

A "store" plugin, for example, opens a `list` view from `packages/list`,
and on `ui/key` with action `install` calls `packages/run` and then
`ui/update` with the new rows.

### Home screen

When Ruvi starts without a file, a directory or text on stdin, a plugin can
draw a home screen (`home` in `config.toml`, `:help options`; decision 0019).
The shipped `config.toml` sets `home = "ruvi-home"` and lists that plugin;
any other plugin can be the home instead.

1. Ruvi draws Frame 1 (the empty editor) without waiting for any plugin.
2. Then it starts the plugin `home` names and sends it `home/show`, with
   the commands the user can type (for hints like `:help`). When that
   plugin is not installed yet (the first start), Ruvi sends `home/show` as
   soon as the background sync installed it, unless the user already started
   working (step 4).
3. The plugin answers with `ui/open` and `"kind": "home"`. The result is
   `{ "view": 0 }`; the plugin animates the home with `ui/update` on view 0,
   at its own pace, and stops updating when the animation is over, so an idle
   Ruvi stays at 0% CPU.
4. The home goes away for good when a file is opened, the text changes or
   Insert mode starts. The plugin gets `ui/closed` with `{ "view": 0 }`; a
   later `ui/open` of a home fails.

A home view:

- fills the editor area (the screen without the statusline and the command
  line) with the theme's background, and Ruvi centers its lines in it. A
  home larger than the screen is not drawn at all, so it is never cut.
- hides the editor's cursor, which would sit on line 1 of the empty buffer
  under it; the command line's cursor still shows when you type `:`.
- has no border, title, legend or keys and never takes the keyboard: every
  key goes to the editor. `keys` and `list` are refused with `-32602`;
  `title`, `width` and `height` are ignored.
- uses the same styles as other views, except that `normal` is the editor's
  text color. Use `brand`, `brand-dark` and `bg` for a logo in half-blocks
  (`▀`, `▄`, `█`).
- can only be opened by the plugin `home` names, after `home/show`, and
  needs the `ui` capability like any view. Other plugins get `-32602`.
  Floats and panels are drawn on top of it.

### Chat screens

A chat-style plugin (an AI agent, for example) shows its answers in a tab
and takes the next message in a box at the bottom of that tab
(decision 0022). Both need only the `ui` capability.

`tab/open` with `"chat": true` opens the tab on a **chat** (decision 0032):
Ruvi draws it, the plugin only sends typed blocks of plain text and then
only what changed (`chat/append`, `chat/write`, `chat/update`). Control
characters but newlines are dropped, and every color comes from the theme
(`:help harness-chat`). A block's `kind` is one of `user`, `agent`, `tool`,
`turn_meta`, `review`, `review_ended`, `question`, `permission` and
`notice`; `id` is the plugin's, unique in its chat. The chat keeps its last
2000 blocks. Only the plugin that opened the tab may change its chat.

1. `tab/open` with `"transcript": true` opens the tab on a **transcript**:
   a buffer the plugin owns, answered as `buffer`. It has no file, is never
   saved, is left out of buffer lists (`:ls`, `:bnext`) and the user cannot
   change it (edits and `u` are refused) but can move, search and yank in
   it as in any buffer. The plugin writes it with `editor/stream/*` (see
   "Writing in real time"); with only `ui`, a stream may open in the
   plugin's own transcript and nowhere else, and no plugin may stream into
   another plugin's transcript. The transcript is deleted when the tab
   closes.
2. `ui/input/open` with that tab docks a text box below the tab's windows,
   drawn by Ruvi in the theme's float colors. It is part of the tab, never
   a float or a split, and takes the keyboard at once. `prompt` is drawn
   before the text and `placeholder`, dimmed, while the box is empty; both
   are shown on one line, control characters escaped. A second input in
   the same tab, or an input in a tab another plugin opened, fails.
3. In the box, keys edit as on the command line. The text wraps and the box
   grows upward up to 8 rows, then scrolls.

   | Key | Does |
   | :--- | :--- |
   | `<CR>` | Sends the text as `ui/input/submit`, empties the box and keeps it open |
   | `<C-j>`, `<S-CR>` | Adds a line |
   | `<Up>`, `<Down>` | Earlier and later texts sent from this box (the last 100) |
   | `<Left>`, `<Right>`, `<Home>`, `<End>`, `<C-b>`, `<C-e>` | Move the cursor |
   | `<BS>`, `<C-h>`, `<Del>`, `<C-w>`, `<C-u>` | Delete as on the command line |
   | `<Esc>`, `<C-[>`, `<C-c>` | Leave the box for the transcript |

   In the transcript, in Normal mode, `i`, `a` or `<CR>` go back to the box.
   Pasted text goes into the box while it has the keyboard.
4. `ui/input/close` removes the box. When the tab closes, Ruvi removes it
   and sends `ui/input/closed`; when the plugin stops, its box goes and its
   transcript stays until the tab closes.

### Questions, flows and reviews

These three calls show something the user acts on with the keyboard. They
are drawn with the theme's colors and go away when their plugin stops.

**Questions.** `ui/confirm` asks a question in the standard choice dialog
(the one Ruvi uses for its own questions) and answers when the user picks:
`{ "choice": "yes" }`. `<Esc>` answers `cancelId`, or `null` without one.
`j`/`k`, the arrows, a choice's `shortcut`, `<CR>` and the mouse work as in
every Ruvi dialog. The title shows `Plugin <name>: ` first, so you always
know who asks. The dialog waits until you are in Normal mode with no other
dialog open, and questions queue up (at most 16 per plugin; 1 to 9
choices).

**Flows.** A flow is a small graph of cards a plugin walks you through, for
example a tour of a change or the steps of a plan:

```json
{
  "title": "Tour",
  "nodes": [
    { "id": "start", "title": "Start", "body": "Read me", "kind": "explain",
      "target": { "kind": "buffer", "path": "src/lib.rs", "line": 10 },
      "actions": [{ "id": "fix", "label": "Fix", "key": "f" }] }
  ],
  "edges": [{ "from": "start", "to": "next", "label": "then" }],
  "mode": "step"
}
```

- `kind` is `explain`, `risk`, `question` or `tip`; each has its theme
  color.
- `target` is where the card points: `buffer` (a file and line; Ruvi opens
  it, with the same rules as `editor/open`), `review` (a file or hunk of an
  open review), `view` or `none`.
- `mode` is `step` (one card at a time) or `map` (the whole graph). Every
  flow gets a map tab of its own, right after its review's tab (`:help
  map-tab`); `map` moves there, `step` stays where you are. The mode then
  follows the tab you are in.
- **Layered maps (optional):** nodes may carry `group` and `tags`, edges may
  carry `tags` and `style` (`default`, `accent`, `ok`, `info`, `warn`,
  `risk` — mapped to theme colors), and `ui/flow/open` / `ui/flow/update`
  accept `filters: [{ id, label, style? }]` and `activeFilter` (`null` shows
  all). The map draws one box for each `group` label between the first node
  and the group's nodes, the filter pills after its title, and dims the
  boxes outside the selected layer. `<CR>` on a group box opens the
  group's own map.
- **Group counts (optional):** `groups: [{ label, countLabel }]` in
  `ui/flow/open` (replaced by `ui/flow/update`) makes the group box read
  `Tests · 5/6 Red→Green`: Ruvi counts the group's nodes that are not
  `risk` out of all of them, and the plugin only names what is counted. A
  group box takes its color from its nodes: red when one is a `risk`,
  green when it counts and none is.
- The step card of a flow that walks through a review shows only in that
  review's tab, beside its code; any other flow's card shows in every tab
  but a map tab. Its keys work only where it shows.
- Keys of the step card, only in Normal mode with no pending keys:
  `j`/`n`/`l`/`<Down>`/`<Right>` next card, `k`/`p`/`h`/`<Up>`/`<Left>`
  previous, `1`-`9` follow that branch, `m` go to the map tab, an action's
  `key` runs it, and `q`/`<Esc>` close the flow. The map tab has keys of its
  own (`:help map-tab`).
- Moving the cursor onto a line a card points to makes that card active.
- An action with `input: true` first opens a one-line prompt (`<CR>` sends,
  `<Esc>` cancels).

**Reviews.** `review/propose` shows edits to files as a diff you accept or
reject hunk by hunk; nothing changes on disk until you finish. Paths must be
in the project, the plugin's data directory or a tab the plugin opened.
Each review opens in a tab of its own: the text before the change on the
left, read-only, and the proposal on the right, which you can edit before
you accept it (it is never written to a file; your edits are what gets
applied). The keys are in `:help keys` ("Plugin review") and `[keymaps]`:
`]c` / `[c` move between hunks and files, `<leader>hah` / `<leader>hrh`
accept / reject the hunk under the cursor, `<leader>haf` / `<leader>hrf` the
whole file, `<leader>hf` applies what you accepted and `<leader>hq` cancels
(nothing is written; closing a window of the review does the same). Either
way the plugin gets `review/resolved`. `layout` picks the view a review
opens in (side by side, or inline with the deleted lines drawn between the
proposal's lines); it is the "recommended" position of `<leader>htv`, and a
view the user picks holds until they return to it.

### Editor access

What `editor/*` returns and accepts, in detail:

- **Buffers** are numbered; `editor/state` lists them with their `path`,
  `filetype`, `version` and `modified`. `mode` is `normal`, `insert`,
  `command`, `select`, `visual`, `visual-line` or `visual-block`.
  `selection` (only in a visual mode) is `[start, end]` with `start` first,
  whichever end the cursor is on.
- **Reading.** `editor/text` with `lines: { "start": 10, "end": 20 }` returns
  lines 10 to 20 inclusive, each ending in `\n` except the buffer's last
  line. An `end` past the buffer is cut to its last line; a `start` past it
  fails with `-32602`. A read that would not fit in one message fails: ask
  for fewer lines.
- **Columns** count characters. The end of a line is the column just before
  its line break, so `{ "line": 3, "col": <length of line 3> }` appends to
  line 3, and a range that ends at `{ "line": 4, "col": 0 }` includes the
  break of line 3.
- **Editing.** `editor/edit` takes any number of edits (up to 100000) in any
  order. They must not overlap and all refer to the text at `version`; Ruvi
  applies all of them or none, as one undo step, and answers the new
  `version` so the next edit needs no new read. An empty list changes
  nothing. A position outside the text or overlapping edits fail with
  `-32602`; a buffer that changed since `version` fails with `-32011`. The
  cursor stays on the text it was on.
- **Events.** `editor/subscribe` sets the full list of events the plugin
  gets from now on (an unknown name fails with `-32602`). Besides the life
  cycle events above there are three state events. Ruvi compares the state
  once per screen update and sends at most one of each per update, so a
  plugin never sees one event per key typed. They carry no text:
  - `TextChanged` `{ "buffer", "version" }`: the text of the active buffer
    changed (by you or by a plugin). Read what you need with `editor/text`.
  - `CursorMoved` `{ "buffer", "cursor": { "line", "col" } }`: the cursor
    moved, or another buffer became active.
  - `ModeChanged` `{ "mode" }`: the mode changed (names as in
    `editor/state`).

### Packages

`packages/list` answers every grammar, server and plugin Ruvi knows, with the
words `:Packages` uses in `status`: `installed`, `update available`,
`not installed`, `found in PATH`, `no build for this platform`, `not in config`
or `not in catalog`. `installed` and `wanted` are versions (for a plugin, the
release or commit). Reading is quick and never waits for another Ruvi.

`packages/run` goes through the same package manager as `:Packages` and the
command line, so a plugin gets the same lockfile, checksums, atomic installs
and rollback. A plugin can only install what the catalogs and your `[plugin.<name>]`
entries already name; it cannot add a download source.

- Names are letters, digits, `.`, `_` and `-` (at most 64 bytes), up to 64
  names per call. Anything else fails with `-32602`.
- **Ruvi asks you** (`y`/`n` on the command line) before it removes anything
  and before any change to a plugin. A `n`, `<Esc>` or `<C-c>` fails the call
  with `-32010`. Other changes (installing or updating grammars and servers)
  run without a question.
- The call **answers when the job ends**: `{ "changes": [{ "name", "ok",
  "message" }] }`, one entry per package, `ok` false when it failed. It may
  wait for you, so Ruvi allows `plugin_host.long_request_timeout_ms` (10 minutes)
  for it instead of `plugin_host.request_timeout_ms`.
- One run at a time: a second call while one is running (or another Ruvi holds
  the package lock) fails with `-32803`.
- When packages of a kind changed, Ruvi reloads them (new grammars and
  servers work at once).

### Writing in real time

To write text as it is generated (an AI answer, for example), use a
stream instead of a series of `editor/edit` calls:

1. `editor/stream/open` with a buffer and a position marks where the text
   goes and answers a `stream` id.
2. `editor/stream/write` adds text after what the stream wrote so far. It
   needs no `version`: Ruvi keeps the stream's place while you type
   elsewhere or another plugin edits the buffer, so a write never fails
   because the text moved.
3. `editor/stream/close` ends the stream. With `"cancel": true` it removes
   everything the stream wrote.

Ruvi collects the writes and puts them in the buffer at most once per screen
update, one insertion per stream, so sending every token as it arrives is
fine. A write is answered once its text is in the buffer. All writes of a
stream are **one undo step**: a single `u` removes the whole answer (if you
change the same buffer in between, the writes after your change are a
second step). Several streams can be open at once, in one buffer or many,
each keeping its own place; a plugin may have up to 16 open and can only
write to its own. A stream ends by itself when its buffer is closed or its
plugin stops; writing to it then fails with `-32602`, and the text written
so far stays.

An AI plugin, for example, subscribes to `TextChanged` to keep its context
fresh, opens a stream at the cursor to write a completion as it arrives,
and applies a larger change the user accepted with one `editor/edit`.
