# Plugin API (writing an external plugin)

A plugin is a separate program, in any language. Ruvi starts it when it is first needed and talks to it in JSON-RPC 2.0 over stdin and stdout, framed with `Content-Length` like LSP. Its stderr goes to `~/.local/state/ruvi/ruvi.log`. This page is version 1 of the protocol.

## Capabilities

A plugin can do nothing by default. It gets a capability only if its manifest requests it and the user lists it in `allow` (`:help packages`).

- `ui` — Open windows, show messages, add commands and keys
- `editor-read` — Read buffers, cursor, mode and editor events
- `help-read` — Read `:help`, what the keys do now and the commands of plugins (`:help plugin-help`)
- `editor-write` — Change buffers, always undoable
- `packages-read` — List packages
- `packages-write` — Change packages; Ruvi asks before any removal and any change to a plugin
- `review` — Propose edits for the user to accept or reject; needs `project-read` too
- `open-links` — Ask the user to open a web page in their browser; Ruvi shows the address and asks every time. It gives no way to a site, which is `sites` below
- `pull-requests` — Answer Ruvi's list of the project's open pull requests (`:help pull-requests`), open the one of a review that the user accepted (`:help open-pull-request`), and send the user's notes on one as a comment (`:help read-pull-request`). It learns the name of the repository, the branch, the title and the text, and the notes with their files and lines, never the code
- `project-read` — Read the project's files
- `project-write` — Create and change the project's files
- `exec` — Start other programs
- `listen-local` — Listen on a Unix socket in its data directory
- `terminal-look` — Read the settings of your terminal and your fonts, to make a picture that looks like it (`:help plugin-sandbox`)

Ruvi checks the first nine on every call. The sandbox enforces the last five, on Linux only. None is for changing the project's `.git`. No capability gives the internet: see `:help plugin-sites`.

## `ruvi-plugin.toml`

At the root of the plugin's repository:

```toml
[plugin]
name        = "store"           # the name in [plugin.<name>]
version     = "0.1.0"
protocol    = 1
description = "A friendlier package store"

[run]
command = ["target/release/ruvi-store"]

[release]                       # only for compiled plugins
assets = { x86_64-linux  = "ruvi-store-x86_64-linux",
           aarch64-macos = "ruvi-store-aarch64-macos.gz" }

[activation]
commands  = [{ name = "Store", desc = "Open the package store" }]
keys      = [{ mode = "n", lhs = "<leader>ys", command = "Store", desc = "Package store" }]
filetypes = []
events    = []
startup   = false

[permissions]
request = ["ui", "packages-read", "packages-write"]
sites   = ["api.example.com"]
```

- `run.command` — Runs with no shell, in the source directory. With a `/` it is a path inside the plugin; without one it is looked up in `$PATH`. Absolute paths and `..` are refused
- `release.assets` — Prebuilt executable per platform, placed at the path in `run.command`. A script needs none
- `activation.commands` — Ex commands: an uppercase letter, then letters and digits. Ruvi shows them in lower case and runs them typed in any case. `args` and `complete` are in `:help plugin-completion`
- `activation.keys` — `mode` is `n`, `x` or `i`; `command` is one of the plugin's
- `activation.filetypes` / `activation.events` — Also start the plugin. What an event in `events` says reaches the plugin only with `editor-read`, and then it needs no `editor/subscribe`
- `activation.startup` — `true` starts it right after the first screen
- `permissions.sites` — The sites it needs (`:help plugin-sites`)

Events: `BufReadPost`, `BufWritePost`, `InsertEnter`, `InsertLeave`, `TextYankPost`, `CursorHold`, `ColorScheme`, `FileDidRename`, `TextChanged`, `CursorMoved`, `ModeChanged` and `SelectionChanged`.

### Publishing a plugin (`plugin-release`)

1. Tag each release `v1.2.3` or `1.2.3`.
2. Attach one executable per platform, named as in `[release] assets`, plain or `.gz`.
3. Attach `SHA256SUMS`, as `sha256sum` prints it.

Platforms: `x86_64-linux`, `aarch64-linux`, `x86_64-macos`, `aarch64-macos`, `x86_64-windows`.

- Ruvi never builds a plugin. It downloads the source at the release's commit and the executable from GitHub, and checks its SHA-256. The hash is locked, so an asset replaced later is refused.
- The path in `run.command` must be free in the repository.
- A platform with no asset fails. A compiled plugin outside GitHub can't be installed.
- While developing, pin a commit with `rev` and build it in `~/.local/share/ruvi/plugins/<name>/source/`.

### Sidecars (`plugin-sidecars`)

Helper programs that users list in the plugin's config. The manifest names the key that holds them, or a list of keys (`config = ["agents", "tools"]`):

```toml
[sidecars]
config = "agents"
```

Every table in `[plugin.<name>.config.agents]` with a `url` is then a sidecar, and needs a `version`. Its name can be under only one of the keys. A `rev` is refused, and project overrides never add one. Its repository has a `ruvi-sidecar.toml`, where other tables are the plugin's own:

```toml
[sidecar]
executable = "my-driver"

[release]
assets = { x86_64-linux = "my-driver-x86_64-linux" }
```

Ruvi installs it after the plugin, with the same rules, in `~/.local/share/ruvi/plugin-sidecars/<plugin>/<name>/`: `bin/<executable>`, `source/` and `installed.toml` (`url`, `version`, `rev`). The plugin runs it; Ruvi never does.

A sidecar that needs another company's program, such as an AI's command line tool, can declare it. Ruvi then installs the newest version from its maker, each time it installs or updates the sidecar's plugin:

```toml
[program]
executable = "tool"
url = "https://downloads.example.com/tool"  # has latest and <version>/manifest.json
key = "maker.gpg"                           # the maker's OpenPGP keyring, in this repository
fingerprint = "0123456789ABCDEF0123456789ABCDEF01234567"
platforms = { x86_64-linux = "linux-x64" }  # the maker's names
```

`manifest.json` gives the SHA-256 of each platform's file, and `manifest.json.sig` is its signature. Ruvi checks both, with `gpgv` from GnuPG, and installs nothing when one is wrong. It never goes back to an older version. The program is in `~/.local/share/ruvi/plugin-programs/<plugin>/<name>/`: `bin/<executable>` and `installed.toml` (`url`, `version`, `sha256`). With `download = false` in the sidecar's table, the user installs it instead.

For a maker that doesn't sign, the sidecar pins one version and the SHA-256 of each platform's archive, a `.tar.gz`:

```toml
[program]
executable = "tool"   # the name it gets in bin/
version = "1.2.3"

[program.downloads.x86_64-linux]
url = "https://downloads.example.com/tool/1.2.3/linux-x64.tar.gz"
sha256 = "..."        # of the archive
member = "tool"       # the executable in the archive
```

Ruvi installs that version and no other, older or newer than the installed one, so a new version waits for a new release of the plugin's sidecar.

### A service (`plugin-service`)

A plugin whose work must go on after Ruvi closes can bring one program of its own. The plugin declares it:

```toml
[service]
command = ["my-daemon"]          # the first word is one of `files`
request = ["project-read", "exec"]  # what it needs

[service.files.my-daemon]
x86_64-linux = "my-daemon-x86_64-linux"
```

- `service/start` runs `command`, and nothing the plugin chooses. No program here can be a path: only a name in `files`.
- Ruvi downloads the files with the plugin, from the same release and with the same SHA-256 check and lock. One that is missing for the platform or wrong fails the install, and the old version stays.
- They go to `~/.local/share/ruvi/plugin-services/<plugin>/<version>-<commit>/`, which no plugin can write to. The commit is there because a tag can move. A version may be running, so its files are never replaced. Old versions are deleted later, except the previous one, kept for a rollback.
- `ruvi --sync` puts back a file that is gone. Removing the plugin deletes them all, and a rollback after that downloads them again.
- With a `rev` pin nothing is downloaded: Ruvi uses the files beside the program in `run.command`, which must be a path inside the plugin. Build them there. A plugin's folder that is a link to your checkout has no service: set `url` to the checkout and pin a `rev`.
- One service per plugin, with 16 files at most. Links are refused.

#### What you give it

The service runs only with a section of its own in `config.toml`:

```toml
[plugin.my-plugin.service]
allow = ["project-read", "exec"]
```

- Its list and the plugin's `allow` are apart: neither gets what is in the other. `env` and `sites` count for both, so the service gets the variables you list there too, such as an API key. The `sites` of a sidecar are for the service alone.
- The words are `project-read`, `project-write`, `exec`, `listen-local` and `terminal-look`. It gets those that `request` names too. When one is missing it doesn't start, and Ruvi shows the line to write. Only `terminal-look` can be missing: the service then starts without it.
- An entry of `[[plugin.<name>.projects]]` can have its own `service = { allow = [...] }`. It replaces the list there, and can't add a service that the plugin's table doesn't have. An entry with an `allow` and no `service` turns the service off there.

#### Its sandbox (`service-sandbox`)

There is one service for each plugin and project, and each runs in its own sandbox. The project is the Git repository around the folder you opened, or that folder when there is none, the repository belongs to another user, or it is a submodule. The settings that count are the repository's. The service reaches all of it, so it doesn't start when an entry of `projects` gives less to a folder inside, or to the repository that a linked worktree belongs to.

| What | By default | With a grant |
| --- | --- | --- |
| System files, and the files Ruvi installed for the service, its sidecars and their programs | read and run (system programs need `exec`) | |
| `projects/<key>/` in the plugin's data directory | read and write | run, with `exec`; Unix sockets, with `listen-local` |
| `shared/` in the plugin's data directory, for all its services | read and write | |
| The rest of the plugin's data, with the folders of other projects | nothing | |
| `config.toml` | only the plugin's table, as it counts in this project | |
| The project, its Git data, other programs, the look of your terminal | nothing | `project-read`, `project-write`, `exec` and `terminal-look` as for a plugin (`:help plugin-sandbox`). `.git` is always read-only. In a linked worktree, `project-read` also reads the main repository's `.git` |
| Your home and everything else | nothing | |

- It needs bubblewrap 0.12 or newer and Landlock. Without one of them it doesn't start, and no key changes that, not even `allow_unsandboxed`. Ruvi uses only a `bwrap` that nobody but root can replace, so one in your home folder doesn't count. A Ruvi that was open before you installed it must be opened again.
- It reaches the internet only through `HTTPS_PROXY`, and only the sites you list: the plugin's, and those of its sidecars (`:help plugin-sites`). Without any, it has no network.
- It gets no file that somebody left open. Some terminals leave files open in the programs they start, and a sandbox can't take that back, so Ruvi closes them before it starts any service.
- These variables say where its files are: `RUVI_SERVICE_DATA` (`projects/<key>/`), `RUVI_SERVICE_SHARED`, `RUVI_SERVICE_CONFIG` (a file like `config.toml`, with that one table) and `RUVI_SERVICE_PROJECT`. `TMPDIR` is in its own folder.
- With `project-read` or `project-write`, `RUVI_SERVICE_IGNORE` is a file with the rules of your global Git ignore file (`core.excludesFile`, or `~/.config/git/ignore`), so that a service that copies the project can leave out what you ignore everywhere. It is empty when you have none, and written again at each start. When Ruvi can't read your rules, the service doesn't start and the message says why. Only your own Git config counts, never the project's or `GIT_CONFIG_GLOBAL`, and the service doesn't see `~/.gitconfig`. A plugin that may change the folder with your ignore file, such as your dotfiles, can choose what is copied.
- With `exec`, a program in `$PATH` that is a link to a folder outside `$PATH` doesn't run, such as one you linked into `~/.local/bin`.
- Your home folder, a folder above it, and one that holds or is in Ruvi's folders have no service. Neither does a project that holds your `config.toml`, such as your dotfiles, or a linked worktree of one. `/tmp` and other folders where programs keep their sockets have none either. A worktree that a service made in its own folder can be opened.
- With `project-write`, it doesn't start in a project where a plugin would only read, such as Ruvi's own repository with the `ruvi` you are running.
- `shared/` isn't a wall between services: one can run or trust what another left there.
- It can connect to a Unix socket that is inside the project or, in a linked worktree, in the main repository's `.git`.
- With `project-write`, it can change repositories nested in the project, their hooks too, and create a `.git` in a folder that has none. Look before you run Git there.
- A bare repository, or a folder inside a `.git`, has no service.
- Closing a linked worktree with an entry of `projects` doesn't close its commits, which are in the repository.
- It never changes the project's own `.git`, which `project-read` lets it read. For commits of its own, it can keep a repository in its folder.

#### Starting it

The plugin calls `service/start` each time it needs the service. The call has no parameters.

- The plugin's `service` section in `config.toml` is the yes: Ruvi asks nothing on the screen. Without it nothing starts, and Ruvi shows what to write. The section stays when you change the plugin's `url`, and then counts for the new one.
- Ruvi must be open in a project.
- One process of Ruvi's own for each user, `ruvi --services` (`ruvi-services` in a list of processes), runs all services. It reads what they may do from your files, not from the window that asks. Ruvi starts it at the first `service/start` that `config.toml` allows, so without a plugin that has a service it never runs. It ends when no window uses it any more and no service is left. It needs Linux.
  - After an update, the next `service/start` replaces it when no service is at work. If the new Ruvi can't use the old one until then, it says so.
  - Windows that share a data directory must also share the config directory and `$XDG_RUNTIME_DIR`.
  - Its errors go to `~/.local/state/ruvi/services.log`, emptied at each start.
  - It makes every sandbox with a copy of the `ruvi` that started it, `~/.local/share/ruvi/plugin-services/ruvi.running`, so you can update or build Ruvi meanwhile. The copy is deleted when it ends.
  - When it is killed, the services and their sandboxes end with it.
- One service serves every window of its project.
- It must stay in the foreground and take the connections of its windows (`:help service-protocol`) within 10 seconds. Otherwise Ruvi ends it.
- It gets the environment every plugin gets, and the variables in the `env` of your `config.toml`, as they count in this project. It starts in `/`, with no terminal.
- Its errors go to `~/.local/state/ruvi/<plugin>-<key>-service.log`, emptied at each start. When a start fails, Ruvi says so in one line, and `:messages` has the last line of the log and where it is, so the plugin doesn't have to say it. The log has no size limit, so write little there.
- An update doesn't interrupt it, and neither does a change of what you give it: both count from its next start. Only a site you take away closes at once. Until then `updatePending` is `true`. When what you took away keeps a new one from starting, `service/start` fails and says that the old one still runs. It ends with its work, or when you remove the plugin.
- It should end by itself when no Ruvi uses it and its work is done. The next call starts it again. A call that comes while it ends waits, and then starts the next one.
- Removing the plugin asks its services to end, in every project, and waits 90 seconds. What is left then is killed. The plugin's data stays.

#### How it talks to Ruvi and to its windows (`service-protocol`)

The plugin connects to the Unix socket in `serviceSocket`, a field of `initialize`. It isn't there without a service that can run. Ruvi takes only connections from a plugin's sandbox in bubblewrap, and hangs up on any other program. The socket exists while the service takes connections. What they say to each other is up to them: Ruvi doesn't read it.

The service gets those connections from Ruvi, over the Unix socket in `RUVI_SERVICES`. Each connection to it starts with one line of JSON that says what it is for. The Rust SDK (`ruvi_plugin_sdk::services`, feature `services`) has the types and the calls.

- `{ "method": "connections/take" }`: Ruvi then sends `{ "method": "connection" }` for each window, with the open connection beside the line (`SCM_RIGHTS`). This also says that the service is ready.
  - It works once for each start. Ruvi hangs up on a second one, which could come from a program that the service runs.
  - To end, the service closes its writing half. No window can connect any more. Ruvi sends the ones that already did, and closes. Then the service has 90 seconds.
  - When Ruvi closes first, the service has to end.
  - A connection that the service has no room for is closed. So read them all the time.
- `{ "method": "sandbox/run", "params": { … } }`: runs a program in a smaller sandbox, with no more than the service has. The connection is the sandbox: when it closes, everything in it ends.
- `{ "method": "service/work", "params": {} }`: the service is at work, for as long as this connection is open. Keep one while there is work. The tray icon shows it (`:help tray-icon`). A service that never says shows as running.
- `{ "method": "sign-in/listen", "params": { "port", "path" } }`: opens a port of this computer for the answer of a sign-in (`:help service-sign-in`). The connection is the port: when it closes, so does the port.

#### The tray icon (`tray-icon`)

While a service runs, Ruvi shows its icon in the system's tray. The menu has one row for each project with a service, which says `working`, `idle` or `running`, and `Quit`. With something still running, `Quit…` asks once more: it ends every service, and what they were doing stops.

It needs a bar that shows `StatusNotifierItem` icons, such as those of KDE Plasma or Noctalia. GNOME needs the AppIndicator extension. `tray_icon = false` turns it off. Linux only.

#### Signing in with the browser (`service-sign-in`)

Some sign-ins end with the browser going to `http://localhost:<port>/<path>`. A service can't have a port of your computer, so Ruvi opens it and passes the answer on:

```json
{"method":"sign-in/listen","params":{"port":45123,"path":"/callback"}}
{"method":"sign-in/listening","params":{}}
{"method":"sign-in/answer","params":{"target":"/callback?code=...&state=..."}}
```

- It needs at least one site, and `open-links` in the plugin's own `allow`, in every folder that the service reaches. Otherwise the answer is `sign-in/refused`, with the `reason`, as when the port is in use.
- Ruvi reads the browser's request itself. The service gets only the path and query, never the browser's cookies or its connection.
- The browser shows a page of Ruvi's that says to go back. It can't say if the sign-in worked.
- One port at a time, 1024 or higher, only on this computer, for 10 minutes at most, and while the service has a site.
- Any page or program can send something to the port. So there can be more than one answer, and the program that signs in must check the `state`. Never log a `target`: it holds the code.

## Running plugins

- `plugin-commands` — The commands show in the `:` popup. A built-in name, or one another plugin has, in any case, is refused, and a range isn't sent yet
- `plugin-keys` — A plugin's key never replaces another. It is bound only when free: not a default, one of yours, an earlier plugin's or a built-in Vim key, nor the start of one, nor starting with one. A `x` key needs all Visual modes free. Ruvi says which keys it refused
- `plugin.<name>.<Command>` — Id of a manifest command, to bind it yourself in `[keymaps]`. For one added while running, use `":Name"`

```toml
[keymaps.normal]
"<leader>ys" = false                    # turn the default key off
"<leader>pp" = "plugin.store.Store"     # use another key
```

- **Data:** each plugin owns `~/.local/share/ruvi/plugin-data/<name>` (`0700`), which survives updates.
- **Crashes:** a crashed plugin starts again on its next use, after a wait that doubles each time. Too many crashes turn it off until Ruvi restarts.
- **Quitting:** Ruvi sends `shutdown` and `exit`, then kills what is left.
- **Limits:** `[plugin_host]` in `:help options`.

### Completing command arguments (`plugin-completion`)

```toml
[activation]
commands = [{ name = "Harness", desc = "Agents", complete = true, args = [
  { name = "new",  desc = "Create an agent" },
  { name = "open", desc = "Open an agent's worktree" },
] }]
```

- `args` — Values of the first argument, one word each, 256 at most. They show even before the plugin starts
- `complete` — `true` lets Ruvi ask the running plugin with `command/complete`: once per argument while `:` is open, waiting 1 second at most. It never starts a plugin to ask

## Sandbox (`plugin-sandbox`)

On Linux, plugins run under [Landlock](https://docs.kernel.org/userspace-api/landlock.html), inside [bubblewrap](https://github.com/containers/bubblewrap) when it is installed. Everything a plugin starts has the same limits.

| What | By default | With a grant |
| --- | --- | --- |
| System files (`/usr`, `/lib`, `/etc`, `/opt`, `/nix/store`) | read | |
| Its source directory | read and run | |
| Its data directory | read and write | |
| Temporary files | `$TMPDIR` in its data directory; `/tmp` is closed | |
| The project | nothing | `project-read`, `project-write` |
| The project's `.git` | nothing | `project-read`; no grant lets it write there, not even `project-write` (bubblewrap) |
| Unix sockets in its data directory | can't create | `listen-local`; programs outside the sandbox can connect |
| Other Unix sockets (D-Bus, ssh agent, Wayland, X11) | blocked (bubblewrap) | |
| The look of your terminal: `~/.config/alacritty`, `~/.config/fontconfig`, `~/.local/share/fonts` and `~/.fonts` | nothing | `terminal-look`, to read |
| Your home and everything else | nothing | |
| Other programs | only its own and its `#!` interpreter | `exec`: system programs, `$PATH`, `~/.rustup`, and `bin`, `registry` and `git` in `~/.cargo`, never its `config.toml` or `credentials.toml` |
| TCP | blocked | only to `sites` (`:help plugin-sites`) |
| UDP and DNS | blocked (bubblewrap) | |
| Signals to other processes | blocked | |
| `io_uring`, kernel keyrings, `perf_event_open`, `userfaultfd`, `bpf`, mounts, user namespaces, kernel TLS, another line discipline for a terminal (`TIOCSETD`), and sockets other than Unix, IP and netlink | blocked | |

It can never gain privileges, read other processes' environment or write core dumps. With bubblewrap it can't see them at all, and it dies with Ruvi. Programs that need a blocked kernel feature don't work in a plugin: `perf`, 32-bit programs, and those with their own sandbox (another `bwrap`, Chromium).

- **Install bubblewrap** with your system's package manager. Without it, Ruvi warns what stays open: the rows marked (bubblewrap), and TCP on kernels older than 6.7.
- If the sandbox can't be set up, the plugin doesn't start. bubblewrap needs unprivileged user namespaces, which Ubuntu 24.04 blocks unless its `bwrap` profile is installed.
- Without Landlock in the kernel, a plugin has only bubblewrap's isolation, and Ruvi warns. With neither, it doesn't start (see below). The `lsm=landlock,...` boot option turns it on.
- `project-write` is close to running code as you: a plugin can change `build.rs`, scripts and nested repositories, which run later outside the sandbox. Without bubblewrap, it can also plant Git hooks.
- To make commits, a plugin with `exec` and `project-read` uses a repository of its own in its data directory, such as `git clone --no-hardlinks <root> <dataDir>/repo`. Set `GIT_CONFIG_GLOBAL=/dev/null`, because it can't read your `~/.gitconfig`, and give the author with `-c user.name=... -c user.email=...`. This doesn't work when the project is a linked worktree or a submodule: a plugin can't read the repository it belongs to. Don't run Git yourself inside a plugin's repository or worktree, because the plugin controls its config.
- A shell script that calls other programs needs `exec`.
- Your home folder, or one above it, is never the project, even with a `.git` in it.
- In a project that holds the socket of `ruvi --services`, plugins get no access to the project. The socket is in `$XDG_RUNTIME_DIR/ruvi/`, in `/run/user/<your id>/ruvi/` when the variable is missing, or in `~/.local/state/ruvi/` when neither is a private directory of yours.
- In a project that holds your `config.toml`, such as your dotfiles, `project-write` only reads: a plugin that changed the file would give itself permissions. The same goes for a project that holds, or is in, the folders of Ruvi's logs and of the plugins, services, language servers and grammars it installed, and for one that holds the plugins' data directories or the `ruvi` you are running, such as Ruvi's own repository with `target/release/ruvi`.
- A plugin gets the project's folder as it was when Ruvi opened it. If the folder is replaced by a link, the plugin doesn't start again until you restart Ruvi. You can open a project through a link of your own, but not through one in a plugin's data directory: there the plugin gets no access to the project.
- Ruvi opens and writes files for a plugin only in the folders it got: the project, its data directory and the tabs it opened, not those of other plugins. If one is replaced by a link, a call that names a file behind the link gets `PERMISSION_DENIED`, also when the plugin opened the folder before.
- With `terminal-look`, a folder that is a link of yours works, such as one to your dotfiles. A file in it that is a link to somewhere else can't be read. Don't keep a password in your terminal's settings if you allow it.
- With `exec` or `terminal-look`, a folder of your `$PATH` or of your terminal's look is left out when a link in the project or in a plugin's data directory leads to it, or when it is or holds your home folder.
- If `.git` itself is a link, `project-write` only reads. So it does in a project that is in Git's own data, such as a bare repository, or that holds this data, or a part of the way to it, outside `.git` (`gitdir: ./.bare`, or a link), or whose `.git` file Ruvi can't read clearly. A linked worktree may hold its repository in its first level.
- `cargo` in a plugin doesn't get your `~/.cargo/config.toml`: with bubblewrap it uses its defaults, without it it stops with "Permission denied" if the file exists. Use the project's `.cargo/config.toml`.

### Sites on the internet (`plugin-sites`)

A plugin reaches no site by default. It reaches one only when its manifest lists it and you allow it in `config.toml`:

```toml
[plugin.weather]
sites = ["api.example.com"]
```

- A site the manifest lists and you don't allow stays blocked. Ruvi says so once, when the plugin starts, with the line to set; `:messages` shows it again.
- Saving `config.toml` applies the list at once. A removed site also loses the connections already open to it.
- The plugin's service reaches the same sites, and those in `sites` of each sidecar's table (`[plugin.<name>.config.<key>.<sidecar>]`, with or without a `url`), which the plugin itself doesn't. While it runs, a site you remove closes at once, and a new one counts from its next start. An entry in `projects` with `sites = []` closes only the plugin's own: to close those of the sidecars in a folder, give the entry its own `config.<key>` too. It can't tell Ruvi which of its programs asks, so keeping them apart is its own work.
- Write each name in full: `example.com` doesn't include `api.example.com`. `*`, addresses, ports, paths and names on your own network are refused.
- The plugin has no network. Its only way out is a filter that Ruvi runs, which opens HTTPS (port 443) to the allowed sites and answers `403` to the rest. Ruvi says once what it turned away, in the message line and `:messages`, or in `services.log` for a service: up to 32 per run of Ruvi or of the service. Programs it starts have the same limit.
- Ruvi gives the filter's address in `HTTPS_PROXY`. A program that ignores this variable doesn't connect. Plain HTTP, UDP, DNS and SSH never do.
- The filter doesn't read what is sent, so an allowed site can receive anything the plugin can read.
- It needs bubblewrap. Without it, and on macOS and Windows, a plugin that lists sites doesn't start, even with `allow_unsandboxed`.

### Smaller sandboxes for a service (`plugin-service-sandboxes`)

A sandboxed program can't make another sandbox. A service that needs one for each thing it runs, such as an agent, asks Ruvi over the Unix socket in `$RUVI_SERVICES`. In Rust, `ruvi-plugin-sdk` does it with the feature `services`:

```rust
let mut sandbox = Sandbox::start(&socket, request, &files)?;
let code = sandbox.wait()?;
```

One connection is one sandbox. The first line is the request, and the answers are lines of JSON too:

```json
{"method":"sandbox/run","params":{"program":"/bin/sh","args":["-c","make"],"workingDir":"/data/work","read":["/usr","/lib","/lib64"],"write":["/data/work"],"execute":["/usr","/bin","/lib","/lib64"]}}
```

- `sandbox/started`, then `sandbox/ended` with the `code`: the exit code, or 128 plus the signal. Or `sandbox/refused` with the `reason`
- `sandbox/failed`, with the `reason`, comes instead of `sandbox/ended` when the program never ran: it doesn't exist or may not run, the sandbox couldn't be made, or it was ended before the program started. The program can't cause or hide this answer. The reason can hold text from the request, such as the program's name: remove control characters before you show it. A program that starts and then doesn't find a library did run
- `program`, `args`, `env`, `workingDir` — What to run. `env` is everything it gets, and other programs of the user can read it: send a secret some other way
- `read`, `write`, `execute` — What it may use, at the same path as outside. A missing path is skipped
- `sockets` — Folders where it may create Unix sockets
- `mounts` — `{ "source", "dest", "write" }` shows something at another path. Without `source`, `dest` is an empty folder, which hides everything there, other mounts too; `/dev/null` covers a file. List `dest` in `read`, `write` or `execute` too, or it can be seen but not used
- `loopback` — `true` lets it use TCP with itself. It never reaches anything else
- `terminals` — `true` lets it open terminals (`/dev/ptmx`), to run a program that needs one and read its screen. They are the sandbox's own: it never sees yours, and they end with it
- `limits` — `cpuSeconds`, `fileBytes`, `openFiles`, `addressSpaceBytes`, and `nice`, from 0 to 19: how far the sandbox steps back when others want the processor too. 19 gets the least
- `stdin`, `stdout`, `stderr` — `true` for each one sent beside the line, in this order, as `SCM_RIGHTS`: only pipes and plain files. The others are `/dev/null`

A sandbox never has more than its service:

- One path that the service can't use that way itself refuses the whole request. Links count as what they lead to.
- A mount inside a folder of `execute` needs a `source` that the service may run too, and a writable one inside a folder of `sockets` one where it may create sockets. Behind a link, or inside a folder that the service can change, this holds for every mount, whenever the request has such a list. `/dev/null` and empty folders are always fine.
- What is read-only for the service stays read-only, such as the project's `.git`. A writable folder that holds one is refused behind a link, or inside a folder that the service can change.
- The system's folders (`/usr`, `/lib`, `/etc`...) are always there, read-only. A read-only mount can cover something in them, but not what Ruvi's own program loads, nor through a link or inside another such mount.
- Closing the connection, or its sending half, ends every process in the sandbox. So does the end of the service. `sandbox/ended` or `sandbox/failed` comes when they are all gone.
- 64 sandboxes at once, with 256 paths each.

It needs Linux with Landlock, and bubblewrap 0.12 or newer, not setuid. Ruvi tries bubblewrap first and refuses one with the flaw CVE-2026-87766. No option turns this off: update bubblewrap with your system's package manager.

To test a service without Ruvi around it, build the example `service_sandboxes` from Ruvi's repository: it answers these requests, and those for a sign-in port, with the same code.

### Without a sandbox: `allow_unsandboxed`

There, a plugin can do everything you can, so it doesn't start unless its table has `allow_unsandboxed = true`. Ruvi then warns once. Allow only plugins you trust.

- **macOS:** no sandbox yet.
- **Windows:** use WSL to get the Linux sandbox.
- **Linux:** only with neither Landlock nor bubblewrap. Otherwise the key changes nothing.

## Limits of memory and processor (`plugin-limits`)

Each plugin has a limit, and its service another. They count all of its processes together.

| Key | For the plugin | For its service |
| --- | --- | --- |
| `memory_mb` | `256` | `1024` |
| `cpu_cores` | `1` | `2` |

```toml
[plugin.my-plugin]
memory_mb = 512

[plugin.my-plugin.service]
memory_mb = 2048
cpu_cores = 4
```

- **Memory:** over the limit, all of its processes end. Ruvi says so, and the plugin starts again on its next use, as after any crash. For a service, it says so when the service starts again.
- **Processor:** at the limit it gets slower, and nothing ends.
- Both are whole numbers from 1. Only you can set them: a plugin that needs more has to say so in its README. An entry of `[[plugin.<name>.projects]]` can't change them. A change counts from the next start of Ruvi, or of the service.
- The sandboxes that a service asks for don't count, such as the harness's agents and their builds. They have limits of their own (`:help plugin-service-sandboxes`).
- A plugin also has at most 2048 processes and threads.
- The user's systemd sets the limits. Where there is none, or it can't, plugins run without them and Ruvi says so. For a service, the reason is in the log of `ruvi --services`.

## Environment (`plugin-env`)

A plugin doesn't inherit Ruvi's environment. API keys, tokens and the D-Bus and ssh agent addresses stay out. It gets only:

- Linux and macOS: `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LANGUAGE`, `LC_*`, `TERM`, `COLORTERM`, `TZ`, `TMPDIR`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`
- Windows: `PATH`, `PATHEXT`, `SYSTEMROOT`, `SYSTEMDRIVE`, `WINDIR`, `COMSPEC`, `TEMP`, `TMP`, `USERNAME`, `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `LANG`, `LC_*`, `TERM`, `COLORTERM`, `TZ`

`env = ["ANTHROPIC_API_KEY"]` in its table passes more, by name. A site you allow can receive it.

## Text from a file (`plugin-config-file`)

A long text for an option can be in a file of yours:

```toml
[plugin.my-plugin.config]
rules = { file = "~/rules.md" }
```

- It works for any option directly in `config`, also in an entry of `projects`. A table with another key beside `file` is the plugin's own option.
- Ruvi reads the file when it starts the plugin or its service, and they get only the text. A change counts from the next start.
- Write a full path or one with `~/`, to a UTF-8 file of at most 32 KiB. A link of your own is fine, but not one in the project or in a plugin's data.
- When it can't be read, the plugin or service doesn't start, and the message names the option and the file.
- A plugin that may change the folder with the file, such as your dotfiles, can change the text. Keep it outside your projects.

## Protocol

- Each message is `Content-Length: <bytes>\r\n\r\n<json>`. No batches.
- Lines and columns start at 0. A column counts Unicode characters.
- A message over `plugin_host.max_message_len` (8 MiB) ends the connection.
- Send little: ask for `lines`, edit ranges, and at most one update per frame (16 ms). With `project-read`, read files from disk.

### Life cycle

1. `initialize` (request): `{ "protocolVersion": 1, "ruviVersion", "name", "granted": [...], "dataDir", "root"?, "serviceSocket"?, "config" }`. `config` is the plugin's own table, with project overrides applied. `serviceSocket` is where its service takes connections (`:help service-protocol`). Answer `{ "protocolVersion": 1, "subscribe": ["BufWritePost"] }`; another version stops the plugin.
2. `initialized` (notification): the plugin may now call Ruvi.
3. `shutdown` (request), then `exit` (notification).

### Errors

- `-32601` — Unknown method
- `-32602` — Bad parameters; nothing happened
- `-32803` — The request failed, or is busy
- `-32010` — Capability not granted, or the user said no
- `-32011` — The buffer changed since `version`: read it again
- `-32012` — The review can't continue that pull request: propose it against the user's files

### Ruvi → plugin

- `command/run` (request) — `{ "name", "args", "range"? }`. Answer `null`; an error is shown to the user
- `command/complete` (request) — `{ "name", "args" }`, where `args` is the text up to the cursor. The argument to complete comes after the last space. Answer `{ "items": [{ "name", "desc" }] }` with all its values; Ruvi filters them and keeps 1000
- `editor/event` (needs `editor-read`) — `{ "event", "buffer"?, "path"?, "oldPath"?, "version"?, "cursor"?, "mode"?, "selection"? }`
- `ui/key` — `{ "view", "action", "line"? }`. A key of the view was pressed; `line` only in a `list`
- `ui/field/submit` — `{ "view", "text" }`. The user pressed `<CR>` in the view's field. It may be a secret: don't log it
- `ui/closed` — `{ "view", "read"? }`. The user closed the view (`read`: `:help plugin-page`)
- `ui/resized` — `{ "view", "cols", "rows" }`. The room of an open view changed, because the terminal or the view did. Sent once for each new size, and not while the screen is too small to draw the view
- `home/show` — `{ "commands": [{ "name", "desc" }], "cols"?, "rows"? }`. The plugin may open the home; lists every command the user can type and the available editor area (`cols`, `rows`), and is sent again if the terminal resizes while the home is open
- `ui/flow/action` — `{ "flow", "node"?, "action", "text"? }`. An action was chosen; `text` only with `input: true`, and no `node` for an action of the whole map
- `ui/flow/closed` — `{ "flow" }`. The user closed the flow
- `ui/input/submit` — `{ "input", "text", "marked"?: [id], "subject"?: id, "images"?: [path] }`. The user sent the text box. `subject` is the `id` of the line over it (`ui/input/subject`), missing when there is none or the user dropped it. `images` are PNG, JPEG, GIF or WebP files, checked by content; a pasted one is `[image N]` in the text, in the order of the list. `marked` lists the chat blocks marked to reply to, in chat order
- `chat/open` — `{ "tab", "block" }`. The user opened a chat block (`<CR>`, or a click on a `review`). Show what it stands for
- `chat/map` — `{ "tab", "block"? }`. The user wants your map (`m`, or `-` when the chat has a place): show it, on the chat's card when it has one, or on that of the task `block`, the selected message
- `ui/pending/open` — `{ "id", "map"?: true }`. The user chose an item of `ui/pending`: open it where they answer, or show its card with `map`
- `ui/input/key` — `{ "input", "action" }`. The user pressed one of the box's `keys`
- `home/action` — `{ "tab", "action" }`. The user chose a menu line of a home tab
- `ui/input/closed` — `{ "input" }`. Its tab closed
- `review/resolved` — `{ "review", "decision": "accepted"|"partial"|"rejected", "applied": [{ "path"?, "buffer"?, "version"?, "deleted"?, "acceptedHunks", "rejectedHunks", "rejectionReasons"?: [{ "baseLine", "baseLines", "reason" }], "text"? }], "pullRequest"?: { "repository", "base", "branch", "commit", "ticket", "unread"? } }`. `baseLine` is the hunk's first line before the change (starting at 1), `baseLines` how many it replaces, and `reason` the user's words (1000 characters at most). `deleted: true` means the file went to the trash. With `pullRequest`, the accepted changes are in `commit`, on the new branch `branch` of `repository` (`owner/name`), and **not** in the user's files. `text` is then what the review accepted of each file, whole and with `\n` line ends, and `deleted: true` a deletion in the pull request (`Pull requests of a review` below). `unread: true`: the user sent it without reading it in Ruvi
- `pull-request/list` (request) — `{ "repository" }`, as `owner/name`: the user looks at the list you asked for with `pull-request/browse`, or refreshes it. Answer within two minutes `{ "pulls": [{ "number", "title", "body"?, "bodyCut"?, "author", "bot"?, "base", "commit", "draft"?, "updatedAt"? }], "signedIn"?, "more"? }`: the open ones, the last changed first, 100 at most. `body` is its text in Markdown, `bodyCut` says that this is only the start of it, `base` the branch it goes into, `commit` its newest one, and `updatedAt` seconds since 1970. `more` says that there are others. The message of an error is shown in the list. Needs `pull-requests`
- `pull-request/open` (request) — `{ "repository", "base", "branch", "commit", "title", "body" }`: the user said yes, and Ruvi pushed `branch`. Open its pull request into `base`, and answer within 30 seconds `{ "number" }`. It can come again for the same branch, so look for an open one first and answer with that, without changing its text. The message of an error is shown, and GitHub's page opens instead. Needs `pull-requests`, and no other plugin may have it
- `pull-request/state` (request) — `{ "repository", "branch" }`: before the question about a review that continues a pull request. Answer within 10 seconds `{ "state": "open"|"closed"|"merged"|"none", "number"? }` for the newest pull request of `branch`; `closed` means without a merge. An error counts as open. Needs `pull-requests`, and no other plugin may have it
- `pull-request/comment` (request) — `{ "repository", "number", "body" }`: the user read the pull request, saw all of `body` and said yes. Add it as one comment, as it is, and answer within 30 seconds `{ "comment" }`, its id on GitHub. It is never a review: don't approve or ask for changes with it. Don't send it twice. The message of an error is shown. Needs `pull-requests`, and no other plugin may have it
- `review/pull-request` — `{ "review", "repository", "branch", "number", "url" }`: the pull request of your finished review is open. It comes after `review/resolved`, or never: then the user opens it on GitHub's page, or Ruvi closed first
- `review/undone` — `{ "review", "files": [{ "path", "buffer"?, "undone" }] }`. After `review/resolved`, accepted code left the user's files (`undone: true`: they undid it, or closed or reloaded the file unsaved) or came back (`false`: they redid it, or went back to that text). Without `buffer` the file is closed

All but the first two and the four `pull-request/` ones are notifications. A plugin that isn't running misses them.

### Plugin → Ruvi

| Method | Needs | Params → result |
| :--- | :--- | :--- |
| `log` (notification) | — | `{ "message", "level": "debug"\|"info"\|"warn"\|"error" }` |
| `ui/notify` | `ui` | `{ "message", "level": "info"\|"warn"\|"error" }` → `null` |
| `ui/open` | `ui` | a view → `{ "view", "cols"?, "rows"? }` |
| `ui/update` | `ui` | `{ "view", ...view }` → `null` |
| `ui/close` | `ui` | `{ "view" }` → `null` |
| `command/register` | `ui` | `{ "name", "desc", "args"?, "complete"? }` → `null`. Adds `:Name` while the plugin runs |
| `editor/state` | `editor-read` | → `{ "cwd", "mode", "active", "cursor", "selection"?, "buffers": [{ "buffer", "path"?, "filetype"?, "version", "modified" }] }` |
| `editor/text` | `editor-read` | `{ "buffer", "lines"?: { "start", "end" } }` → `{ "text", "version" }`. Refused for the code of a pull request that the user reads (`:help read-pull-request`) |
| `editor/subscribe` | `editor-read` | `{ "events": [...] }` → `null` |
| `editor/diagnostics` | `editor-read` | `{ "buffer"? }` → `{ "diagnostics": [{ "buffer", "path"?, "line", "col", "endLine", "endCol", "severity": "error"\|"warning"\|"info"\|"hint", "source"?, "code"?, "message" }] }`. Without `buffer`, every open buffer |
| `editor/diagnostics/set` | `ui` + `editor-read` | `{ "buffer", "version"?, "diagnostics": [{ "line", "col"?, "endLine"?, "endCol"?, "severity", "code"?, "message" }] }` → `null`. What you mark as wrong in the buffer (`:help plugin-diagnostics`) |
| `help/topics` | `help-read` | → `{ "topics": [{ "name", "title", "aliases", "text" }] }`. Every page of `:help` (`:help plugin-help`) |
| `help/keys` | `help-read` | → `{ "leader", "localLeader", "keys": [{ "context", "keys", "desc" }], "off": [...], "commands": [{ "name", "desc", "args" }] }`. What the keys do now (`:help plugin-help`) |
| `editor/edit` | `editor-write` | `{ "buffer", "version", "edits": [{ "start", "end", "text" }] }` → `{ "version" }` |
| `editor/stream/open` | `editor-write` * | `{ "buffer", "at": { "line", "col" } }` → `{ "stream" }` |
| `editor/stream/write` | `editor-write` * | `{ "stream", "text" }` → `null` |
| `editor/stream/close` | `editor-write` * | `{ "stream", "cancel"?: false }` → `null` |
| `editor/open` | `ui` + `project-read` | `{ "path", "line"?, "col"?, "target"?: "current"\|"tab"\|"split", "focus"?: true }` → `{ "buffer" }`. `current` goes to the file's tab, or opens one; `tab` never takes over an empty tab; `split` does the same as `tab` in the terminal, which never splits the screen. Only in the project, the data directory or a tab the plugin opened |
| `tab/open` | `ui` | `{ "root", "title"?, "focus"?: true, "transcript"?: false, "chat"?: false, "home"?: false, "atStart"?: false }` → `{ "tab", "buffer"? }`. `root` is in the project or the data directory, or, with `project-read`, one of the project's worktrees; anything else fails with `-32010`, also when it doesn't exist. A `..` counts only inside those folders: name a worktree by its full path. The tab closes when the plugin stops |
| `chat/append` | `ui` | `{ "tab", "blocks": [{ "id", "kind", "text", "task"?, "subject"? }] }` → `null`. All blocks or none |
| `chat/write` | `ui` | `{ "tab", "block", "text" }` → `null`. Adds text to the end of a block |
| `chat/update` | `ui` | `{ "tab", "block", "text", "task"? }` → `null`. Replaces a block's text, and the `task` of a block that has one |
| `chat/pending` | `ui` | `{ "tab", "blocks": [id] }` → `null`. The blocks that wait for the user, replacing the last set; an empty list clears it. They are counted in the statusline and listed by `<leader>hp` |
| `chat/place` | `ui` | `{ "tab", "trail": [text], "name"?, "map"? }` → `null`. Where the chat is on your map: Ruvi shows the steps over the chat (up to 8, the outermost first), and `-` asks for its card with `chat/map` (`m` sends it from any chat, with `block` when the selected message is a task). `name` is what the pending list calls the chat. An empty `trail` takes the line away. `map` has the fields of `ui/flow/open`, with the chat's node `active`: Ruvi draws it as the chat's minimap (`:help map-minimap`) and opens no flow. Send it again when it changes; without it, the minimap goes |
| `ui/pending` | `ui` | `{ "items": [{ "id", "kind", "text", "place"? }] }` → `null`. What waits for the user outside your open chats, replacing the last set (up to 200). `kind` is one word of up to 12 characters, and the others one line of up to 256. List nothing that `chat/pending` already has |
| `tab/focus` | `ui` | `{ "tab", "block"? }` → `null`. `block` also selects that block of the tab's chat. Goes to a tab the plugin opened |
| `browser/open` | `open-links` | `{ "url" }` → `{ "opened" }`. Asks the user to open a web page in their browser, showing the site and the address. `opened` is `false` when they say no or copy the address instead, and `true` once the browser's command started. Only `https://`, up to 1,000 characters, and the site is a plain host name: no user, port or IP in brackets |
| `pull-request/browse` | `pull-requests` | → `null`. Shows the open pull requests of the project in a tab that Ruvi draws, with its own keys, and asks you for them with `pull-request/list` |
| `service/start` | a `[plugin.<name>.service]` section | → `{ "state": "started"\|"running", "updatePending" }`. Starts the plugin's service if it isn't running (`:help plugin-service`). `updatePending` is `true` when the one that runs has another version or other permissions than a new one would |
| `home/update` | `ui` | `{ "tab", "logo"?, "status"?, "accent"?, "message"?, "menu"? }` → `null`. Replaces what a home tab shows |
| `home/close` | `ui` | `{ "tab" }` → `null` |
| `ui/input/open` | `ui` | `{ "tab", "prompt"?, "placeholder"?, "keys"?: [{ "key", "action", "desc"? }], "images"?: false }` → `{ "input" }`. With `images`, the user can add images (`:help images`), and `ui/input/submit` lists them. `keys` are the plugin's own keys while the user writes, one key each, and none the box uses |
| `ui/input/restore` | `ui` | `{ "input", "text" }` → `null`. Gives back a text that could not be used, unless the user already wrote another |
| `ui/input/status` | `ui` | `{ "input", "status": [{ "text", "style" }] }` → `null`. One line of styled text for the statusline, after the tab's name, such as a mode. Replaces the last one; empty shows nothing |
| `ui/input/subject` | `ui` | `{ "input", "subject"?: { "id", "label", "text", "without" } }` → `null`. A line over the box that says what its messages are about, such as `About GOAL Save big files faster`. It stays after sending. `<BS>` in the empty box takes it away without asking you, and the next `ui/input/submit` has no `subject`; `without` says what that does, after the key. Replaces the last one; leave `subject` out to take it away. Each is one line: `id` of 1 to 128 characters, `label` up to 12, `text` up to 256, `without` up to 60 |
| `ui/input/close` | `ui` | `{ "input" }` → `null` |
| `ui/confirm` | `ui` | `{ "title", "message", "choices": [{ "id", "label", "shortcut"? }], "kind"?, "cancelId"?, "defaultId"?, "approveId"?, "chat"?: { "tab", "block" } }` → `{ "choice" }` |
| `ui/flow/open` | `ui` | a flow → `{ "flow" }` |
| `ui/flow/update` | `ui` | `{ "flow", "title"?, "nodes"?, "edges"?, "upsertNodes"?, "upsertEdges"?, "removeNodes"?, "removeEdges"?: [{ "from", "to" }], "active"?, "mode"?, "filters"?, "activeFilter"?, "groups"?, "paths"?, "columns"?, "summary"? }` → `null` |
| `ui/flow/focus` | `ui` | `{ "flow", "node"?, "mode"? }` → `null` |
| `ui/flow/close` | `ui` | `{ "flow" }` → `null` |
| `review/propose` | `review` + `project-read` | `{ "title"?, "description"?, "layout"?: "side_by_side"\|"inline", "list"?, "changes": [{ "path"? \| "buffer"?, "version"?, "edits": [...] } \| { "path", "delete": true }], "pullRequest"? }` → `{ "review" }` |
| `review/update` | `review` + `project-read` | `{ "review", "description"?, "changes"?: [...], "pullRequest"? }` → `null`. Proposes an open review again, against the user's files as they are now. Edits of the proposal stay, and so does the answer to each change that still does the same in the same place; the others wait again. A file left out stays, with nothing proposed |
| `review/focus` | `review` | `{ "review", "file"?, "hunk"?, "layout"?, "note"? }` → `null` |
| `packages/list` | `packages-read` | → `{ "packages": [{ "kind", "name", "status", "installed"?, "wanted"? }] }` |
| `packages/run` | `packages-write` | `{ "op": "install"\|"update"\|"remove"\|"rollback", "kind": "grammar"\|"server"\|"plugin", "names": [...] }` → `{ "changes": [{ "name", "ok", "message" }] }` |

\* Or `ui`, in the plugin's own transcript.

### Views

A view is a window Ruvi draws for the plugin, in the theme's colors:

```json
{
  "kind": "float",
  "title": "Store",
  "width": 60,
  "height": 70,
  "list": true,
  "lines": [
    [{ "text": "rust", "style": "accent" }, { "text": "  installed", "style": "ok" }]
  ],
  "keys": [{ "key": "i", "action": "install", "desc": "install" }]
}
```

- `kind` — `float`, `panel-right`, `panel-bottom` or `home`
- `title` — On the first row. Ruvi writes `Plugin <name>` beside it, and leaves out a title's own `Plugin <name>:` start
- `width` / `height` — Percent of the screen. A `float` is only as tall as its lines need, and `height` is the most it takes
- `style` / `bg` — Text and background: `normal`, `title`, `muted`, `accent`, `key`, `ok`, `warn`, `error`, `info`, `brand`, `brand-dark` or `background` (the screen's, for text on a color, or another of the theme's where that is hard to read). Colors are refused
- `list` — `true` adds a cursor line, sent as `line` in `ui/key`
- `cursor` — Line to move the cursor line to, from 0. Without it, a new view starts on the first line and an update keeps the line
- `selectable` — Lines of a list the cursor may stop on, from 0, in rising order: the choices. Headings, notes and empty lines stay out; the view still scrolls to show them. Without it, every line. An older Ruvi ignores it
- `keys` — One key each, such as `i`, `<CR>` or `<C-r>`; no sequences. One with `"reads": true` works only on a card that the user could read (`:help plugin-cards`)
- `field` — A box for one line of text (`:help plugin-field`)
- `copy` — A line the user can copy whole (`:help plugin-copy`)
- `details` — What shows under a list about the line the cursor is on (`:help plugin-details`)
- `cards` — Lines of a list that are one choice, such as a question with its answers (`:help plugin-cards`)
- `page` — Your name for a text, to hear when the user could read all of it (`:help plugin-page`)

`cols` is how many columns a line has before it wraps and `rows` how many rows of content can show at once, above the keys. Lay lines out for them; without them, as from an older Ruvi, don't assume a size. A column is a terminal cell: a wide character, such as `漢`, takes two.

Ruvi scrolls (`j`/`k`, arrows, `<C-d>`/`<C-u>`, `g`/`G`, wheel), closes with `q`/`<Esc>`, closes with `:` too and opens the command line (not a view with a `field`, nor one whose `keys` have `:`), lists the keys at the bottom (`<CR>` as `Enter`, `<C-r>` as `Ctrl-r`), and says which part of a long list shows. A left click on a line of a list that the cursor may stop on moves it there, and presses the view's `<CR>` key if it declares one. Panels cover the editor. The newest view has the keyboard. `ui/update` replaces everything. The cursor stays on its line while there is one. A view with nothing to choose stays scrolled where it was while its `title` is the same, and starts at the top with another one: give each page a title of its own. Control and invisible characters show their code (`:help invisible`). Limits: 8 views per plugin and 10,000 lines per view.

#### A text field (`plugin-field`)

A view can ask for one line of text, such as a code to sign in with:

```json
"field": { "label": "Code", "mask": "all-but-start", "at": 4 }
```

- `label` — What to write, up to 80 characters, shown over the field
- `mask` — `all` shows a dot for each character. `all-but-start` keeps the first ones readable, at most 10 and never over a third of the text. Without it, the text shows
- `at` — How many of the view's lines go above the field. Without it, all of them. In a `list`, the lines above are plain text and the ones below are the choices; `line` still counts from the first line of the view

The field has the keyboard first:

| Key | Does |
| :--- | :--- |
| `<CR>` | Send the text as `ui/field/submit`, and empty the field. An empty one sends nothing |
| `<Tab>`, `<S-Tab>`, `<Down>` | Go to the choices; `<Tab>`, or `<Up>` on the first one, comes back |
| `<Left>`, `<Right>`, `<Home>`, `<End>`, `<C-b>`, `<C-e>` | Move |
| `<BS>`, `<C-h>`, `<Del>`, `<C-w>`, `<C-u>` | Delete, as on the command line. `<BS>` in the empty box drops the subject over it |
| `<Esc>`, `<C-[>`, `<C-c>` | Close the view |

A window with a field opens as a question does: once the user stopped typing for `question_delay`, and not while they write in a file or a chat. Over a window of your own it only waits for the pause. `ui/open` answers at once even so. The field takes its first key or paste after another pause, once it was on the screen for `question_delay`. So does a field that `ui/update` adds or whose `label` or `mask` it changes. A click on the window does nothing until it was on the screen for `question_delay`.

Pasted text goes in the field and waits for `<CR>`; line breaks in it become spaces. A field holds 16,384 characters. The view's own `keys` work only on the choices, and can't be `<Tab>` or `<S-Tab>`.

You get the text only when the user sends it, and Ruvi keeps no copy. `ui/update` keeps what is typed while `label` and `mask` stay the same, and empties the field otherwise. While a field has the keyboard, a view that another plugin opens goes under it. An older Ruvi ignores `field`.

#### Text to copy (`plugin-copy`)

A view can let the user copy one of its lines, such as a web address too long to select by hand:

```json
"copy": { "text": 5, "choice": 8 }
```

- `text` — The line to copy, from 0. Send it as one line, however long: Ruvi wraps it, and copies it without the wraps or the spaces around it. The cursor doesn't stop on it
- `choice` — Line of a list that copies it when the user chooses it. You still get its `ui/key`

A click on the text copies it too, and so does `y` when no field has the keyboard, so `keys` can't have `y`. Some of the text must be on the screen, so put the choice near it. Ruvi marks the text as selected, and says in the message line that it copied it. Without a system clipboard, as over SSH, it asks the terminal to copy it (OSC 52), which gives no answer. This works with any value of `clipboard` in `config.toml`.

The text has at most 4096 characters, none of them control or invisible, and shows in Ruvi's own style. A view that breaks this is refused. An older Ruvi ignores `copy`.

Only the user copies and pastes. No message lets a plugin put text in the clipboard, read the clipboard or a register, or make Ruvi paste. You aren't told whether the user copied.

#### More about the chosen line (`plugin-details`)

A list can show more about the line its cursor is on, such as the text that the line is the title of:

```json
"details": [{ "line": 2, "lines": [[{ "text": "The lock is taken in chats.rs." }]] }]
```

- `line` — The line it is about, from 0: one the cursor may stop on. In rising order, each at most once
- `lines` — What it says, as the view's own `lines`. The cursor never goes there

Ruvi shows them under the list, below a rule, and changes them as the cursor moves. You send them all with the view and aren't told where the cursor is. The longest one sets the room, so nothing moves, but a long list keeps half of the window. A longer one ends in `…`, and a window with too little room shows only the list. Their lines count for the 10,000 of the view. An older Ruvi ignores `details`.

#### Lines that are one card (`plugin-cards`)

A list can have cards: some lines that belong together and are chosen as one, such as a question, its reason and its answers.

```json
"cards": [{ "id": "ask-41", "first": 1, "last": 4, "waits": true }],
"keys": [
  { "key": "y", "action": "allow", "desc": "allow once", "reads": true },
  { "key": "o", "action": "open", "desc": "open its chat" }
]
```

- `id` — Your name for the card, no other card's. `ui/key` sends it back as `card`. Use it and not `line`: a key can be on its way while you send an update, and then the line is another card's
- `first` / `last` — Its lines, from 0. Cards are in rising order and share no line
- `waits` — The card needs the user, and its bar has the color for that. Say it in the text too

Ruvi draws each card as a block with a bar. The cursor goes from card to card and nowhere else, so a view with `cards` can't have `selectable`, `field` or `copy`. `j` and `k` go to the next card, and `<C-d>` and `<C-u>` half a window of rows. A card taller than the window scrolls to its end first. A click anywhere on a card chooses it. After an update without `cursor`, the cursor stays on the card with the same `id`.

A key with `"reads": true` answers the chosen card, so it works only once the user could read it: every row of the card was drawn, the last one `question_delay` ago, with nothing over the window. Until then you get no `ui/key`, and Ruvi scrolls to the first row that wasn't drawn. The user must read a card again when its text changes, or when an update puts it under the cursor in place of another. One that only moves must stand still for `question_delay`. Without a chosen card the key does nothing. Put all that the user has to know in the card: Ruvi doesn't check `details` or other lines.

An older Ruvi ignores `cards` and `reads`, and sends the key at once. If an answer matters, require a Ruvi that has them.

#### A text that was read (`plugin-page`)

Ruvi can tell you that the user could read all of a text, such as one page of a plan:

```json
"title": "Plan  2 of 4",
"page": "sha256-of-this-page"
```

`page` is your name for the text, for example its hash. Once the user could read it, `ui/key` and `ui/closed` have `"read"` with that name. They could when every row was drawn, the last one `question_delay` ago, with nothing over the window. So a page longer than the window counts only after the user scrolled over all of it. Until then, `read` is left out.

Go by the name in `read`, not by the page you sent last: a key can be on its way while you turn the page. The user must read a page again when its text or its name changes. A view with `page` can't have `list` or `field`. Ruvi knows that a row was on the screen, not that someone read it.

An older Ruvi ignores `page` and never sends `read`.

### Home screen

Only the plugin that `home` names can draw it, once, after `home/show`:

1. Ruvi draws the first screen, then sends `home/show`. On the first start, it waits for the plugin to install.
2. The plugin calls `ui/open` with `"kind": "home"` and gets `{ "view": 0 }`. It may animate with `ui/update`, but must stop, so Ruvi stays idle.
3. The home goes away for good when a file opens, the text changes or Insert starts. The plugin gets `ui/closed`.

It fills the editor area and centers its lines. It has no border, title or keys, and never takes the keyboard. `keys` and `list` are refused. One larger than the screen isn't drawn.

### Home tab

`tab/open` with `"home": true` opens a start screen the user can write in, which Ruvi draws. A plugin has one: asking again goes to it.

1. `home/update` sends all it shows. `logo` is a list of lines of styled text, as in a view. `status` is one such line, inside the box. `accent` is the style of the bar on the left. `message` is one styled text shown under the box, such as why something failed.
2. `ui/input/open` adds the text box, drawn inside the home. Its `keys` with a `desc` show under it, `<CR>` as `Enter` and `<C-o>` as `Ctrl-o`.
3. When the box loses the keys (`<Esc>`), the `menu` takes its place, up to 12 lines: `{ "key", "desc", "kind"?, "action"?, "note"?, "noteStyle"? }`. `kind` is `action` (sends `home/action`), `write` (goes to the box) or `pending` (opens the list of what waits for the user, which Ruvi counts). A menu key wins over the same key in Normal mode.

The other keys of the menu are the `home` table of `[keymaps]`:

| Key | Does |
| :--- | :--- |
| `j`, `k`, `<Down>`, `<Up>` | Next and previous line |
| `gg`, `G` | First and last line |
| `<CR>` | Open the line |
| `i`, `a`, `I`, `A` | Write, with the text you had |
| `q` | Close the home |

To be the first screen, the plugin `home` names answers `home/show` with `"atStart": true`. The home then takes the place of the empty tab. It is refused once the user started working.

### Chat screens

1. `tab/open` with `"transcript": true` opens a buffer the plugin owns. The user can move, search and copy in it, not edit it. It isn't saved or listed, and goes away with the tab. The plugin writes it with `editor/stream/*`, and no other plugin can.
2. `tab/open` with `"chat": true` opens a chat that Ruvi draws (`:help harness-chat`). The plugin sends typed blocks of plain text, then only what changed, with `chat/*`. `kind` is `user`, `agent`, `tool`, `turn_meta`, `review`, `review_ended`, `question`, `permission`, `notice` or `warning` (drawn in the theme's warning color) or `image` (`text` is an absolute path; Ruvi draws a card and opens the file in the user's viewer; the file must be in the project, your data folder, the root of a tab you opened, or be an image the user sent you), and `id` is unique in the chat. `task` and `subtask` are work that goes on apart from the chat, on one line each: `text` is its title and `task` is `{ "state": "working"|"waiting"|"done"|"failed"|"stopped", "name", "note"?, "open"? }`. Ruvi draws a mark for the state, the name, the title cut to the room left, and `note` (the state in your words) at the right. A `subtask` is a branch of the message above it. A selected `task` shows what `<CR>` does, which is `open`, and `m`. A `user` block may have `subject`, `{ "label", "text" }`: what the message was about, on one line over its text, with the limits of `ui/input/subject`. Control characters but newlines are dropped, a block holds up to 65536 characters, and the chat keeps its last 2000. No other plugin can change it.
3. `ui/input/open` docks a text box at the bottom of that tab, one per tab. It grows up to 8 rows. When the plugin stops, the box goes and the transcript or chat stays.

| Key | Does |
| :--- | :--- |
| `<CR>` | Send, and keep the box |
| `<C-j>`, `<S-CR>` | New line |
| `<Up>`, `<Down>` | Earlier and later texts (the last 100) |
| `<Left>`, `<Right>`, `<Home>`, `<End>`, `<C-b>`, `<C-e>` | Move |
| `<BS>`, `<C-h>`, `<Del>`, `<C-w>`, `<C-u>` | Delete, as on the command line |
| `<Esc>`, `<C-[>`, `<C-c>` | Go to the transcript; `i`, `a` or `<CR>` come back |

### Questions

`ui/confirm` uses Ruvi's own dialog and answers `{ "choice": "<id>" }`. `<Esc>` answers `cancelId`, or `null`. By default the cancel choice (or the last choice if `cancelId` is omitted) is selected initially; pass `defaultId` to pre-select another choice. `approveId` names the yes, such as "allow once" or the answer you recommend: the user's approve key picks it and shows on it. It can't be the cancel choice, so never name "always", nor a yes that deletes. A `shortcut` is one letter; numbers and `j`, `k`, `q` are dropped. `kind` says what an answer risks and only changes the look: `plain` (default), `caution` for a permission, in the warning color, or `danger` for something destroyed for good, in the error color with `Can't be undone` over the message. Ruvi 0.3.3 and older ignore it. Ruvi writes `Plugin <name>` beside the title, and leaves out a title's own `Plugin <name>:` start. It waits for Normal mode, for other dialogs, for a text box the user is writing in, and until no key was pressed for `question_delay`. Over a window of the same plugin it needs neither Normal mode nor an empty text box, and waits again if that window closes first. The question of `browser/open` waits the same way. The user can answer only after the whole message was on the screen; a long one scrolls. Limits: 1 to 9 choices, 16 questions waiting per plugin, 80 characters in the title and in a label, 64 in an id and 2000 in the message.

With `chat`, the question goes in that block of the plugin's own chat instead of a dialog, and takes no key until the user goes to it. Ruvi shows the title, the message and the answers in the block, so its old text goes. The block must exist, and has one question at a time. When the plugin changes the block, the question ends with a cancelled error; do so when you stop waiting. `:help harness-chat` has the keys.

### Flows

A flow is a graph of cards, for a tour or a review:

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

- **`kind`:** `explain`, `risk`, `question` or `tip`.
- **`target`:** `buffer` (`path`, `line`, `endLine`; opens the file with the permissions and limits of `editor/open`, so without `project-read` the card shows, nothing opens and Ruvi tells the user), `review` (`review`, `file`, `hunk` or `line` and `endLine`, `side`, `layout`), `view` (`view`, `line`) or `none`. Moving onto a target's line selects its card. Lines are 0-based and inclusive, of the proposal, or of the old text with `side: "old"`; Ruvi finds the changes they touch.
- **`id`:** can't start with `ruvi:`. Those are the nodes Ruvi adds to a review's map for the changes that no node of the plugin is about (`:help map-review`).
- **`title`:** Ruvi writes your plugin's name beside it. A title that starts with `Plugin <name>:` loses those words.
- **`mode`:** `step` shows one card at a time; `map` shows the graph in its own tab (`:help map-tab`).
- **Moving around a map** is Ruvi's, the same for every plugin, with no code of its own: dragging an empty space with the mouse, keeping the box selected by the keys in the middle up to the map's edges, and gliding there (`:help map-tab`).
- **`active`:** the first card shown; the first node by default. On an open map of cards, `active` in `ui/flow/update` and `node` in `ui/flow/focus` select that card and go to the map it is on, once no menu or text box is open. Leave them out to keep the card the user is on.
- **`actions`:** `input: true` asks for a line of text first, with an optional `placeholder`. On a map of cards, the text box opens beside the card and never sends an empty text.
- **Actions of a whole map, optional, for `tree`:** `actions: [{ id, label, hint?, key? }]` on the flow, for what is about the map and not one node, such as running its tests. They are in the bar under the map, with `hint` or else the label, and in its right-click menu, with the label. A `key` runs one from any node, but not over a node's code; it must be a letter or digit that `[keymaps.map]` doesn't use, else the action is only in the menu. `ui/flow/action` then has no `node`. `ui/flow/update` replaces the list, so a `hint` can say that it is running. A map of cards refuses them: give them to its cards. Ruvi 0.3.3 and older ignore them.
- **Layers, optional:** nodes have `group` and `tags`; edges have `tags` and `style` (`default`, `accent`, `ok`, `info`, `warn`, `risk`); the flow has `filters: [{ id, label, style? }]` and `activeFilter` (`null` shows all).
- **Group counts, optional:** `groups: [{ label, countLabel }]` makes a group's box read `Tests · 5/6 Red→Green`. Ruvi counts the nodes that aren't `risk`; the plugin only gives the label. The box is red with a `risk` in it, and green when it counts and has none. `ui/flow/update` replaces the list.
- **Steps of a review's map, optional:** `paths` tells the changes in the order that they happen, as Ruvi shows an explained pull request (`:help read-pull-request`). `s` switches between the steps and your own groups (`:help map-steps`).

  ```json
  "paths": [
    { "title": "You press the key twice", "steps": [
      { "title": "The second key does nothing", "nodes": ["lib-1"] },
      { "title": "A message says why", "when": "it still runs", "nodes": ["lib-2"] } ] },
    { "title": "Tests and help", "group": true, "steps": [ { "title": "The tests press it twice", "nodes": ["test-1"] } ] }
  ]
  ```

  - `title` completes "When …", or names a `group` of steps with no order between them. No two are the same. A step's `title` is a short, full sentence, at most 80 characters. `when` completes "If …", for a step beside the main way.
  - `nodes` names nodes of the flow: a step only says where they are, and each keeps its own target, actions and answer. Name all nodes but the first, which is about the whole review. A selected step shows the `body` of its nodes, and the `warn` and `risk` texts of their cards are at the end of its row, so an update of a node changes its step too. A node is in the first step that names it. Ids of no node are left out, and so is a step with none.
  - Ruvi puts changes that no step has in a group of its own, `Not explained`, and other nodes, such as what you checked, under their own `group`, or else in `Also on this map`.
  - `ui/flow/update` replaces them, and an empty list takes them away. Steps that come once the user moved on the map don't change it until the user presses `s`.
  - Limits: 16 paths and 64 steps. Only for a `tree` map of a review. Ruvi 0.6.0 and older ignore them.
- **`layout`, optional:** `tree` (the default), `around`: each node no edge reaches in the middle of its map, with its nodes around it (`:help map-cards`), `columns`: a board, `stages`: a timeline (`:help map-board`), or `modules` and `grid`: the parts of a program (`:help map-parts`). A flow with any of them but `tree` is always a map, and only in its own tab, which `ui/flow/focus` goes to.
- **A board:** `columns: [{ label, style? }]` names its columns from left to right, also the empty ones, and the `group` of a node is the label of its column. The cards of a column are in the order of `nodes`. A `group` that is no column gets one after them, and a node with no `group` is only on the map. Everything said here of the cards of an `around` map holds for those of a board, but edges and `place` are for the map only. While the user is on a card's `map`, the board shows the cards of that map. `ui/flow/update` replaces `columns`; send a node with another `group` to move its card.
- **A timeline:** `stages: [{ label, style? }]` names its columns, and a card's `stage` is the label of its own. It works as a board does, and `ui/flow/update` replaces `stages`. `after` on a card lists the ids that have to end before it: Ruvi draws an arrow from each one that is on the timeline.
- **Folders over a timeline, optional:** `folders: [id]` names the nodes that are folders, such as the versions of a project, in order, and `folder` on a card is the id of its own. The timeline shows the cards of one folder at a time. The folders have a tab with their `label`, then their title and `lines`, which are for you to count. An edge between two that are side by side draws a line there.
  - An open folder shows its cards with a `stage`, each to the right of those in its `after`. The others it holds, such as the done ones, don't show. When none has a `stage`, it lists them all, one row each: `label`, title and `status`.
  - A folder is on no map or board. Nor is a card with a `folder` but no `map` or `place` on a map: give a task one of them. A card with a `stage` and no known `folder` is in the first folder. An id that is no node doesn't show until it is.
  - `ui/flow/update` replaces `folders`. Ruvi 0.4.0 and older ignore it, and put the folders on the outer map as cards.
- **Several views of the same cards:** give the flow `columns` or `stages`, and also edges or places. `<Tab>` goes through them, with the plugin told nothing, and `layout` is the one shown first. `mapName` on `ui/flow/open` is what the map is called beside the other views (`Map` by default). Ruvi 0.4.0 and older ignore `stages`, `mapName`, `stage`, `after` and `waits`, and refuse `layout: "stages"`, so send `around` with `stages`.
- **The parts of a program:** `layout: "modules"` with a node for each part, and an edge from each part to those that it uses, in the order their cards should have. `folders: [id]` names the nodes that are folders and `folder` on a card is the id of its own; a part without one is beside the folders. Ruvi goes from the folders to what is in one, then to one part with those around it.
  - `detail: [{ label, style?, text }]` on a card is the explanation beside the part the user is on: up to 8 texts, each under its `label`, or going on with the one before without it.
  - `grid` is the other way to see them, without the folders, for cards with a `place`: a cell counted from the first card. Give every part a place, or none.
  - `layout` is the one shown first, and `<Tab>` goes to the other, with the plugin told nothing.
  - Ruvi 0.4.0 and older refuse both layouts.
- **`waits: true` on a card:** it waits for the user. The first line counts these cards over all the maps, and `<C-n>` goes to the next one. Set it on the card to answer, not also on the team that holds it.
- **`card` on a node, for `around`:** `{ label, border, style, status?, lines }`. `label` says what the node is (`PROJECT`). `border` is `none`, `double`, `rounded`, `dashed`, `square`, `open-folder` or `heading` (below), or `folder`: a tab with the label, then a line in the card's color to its width, over a body tinted with that color and no line around it. A folder with no `style` has the theme's group color (`map_group_fg`). `status` and each run of text in `lines` are `{ text, style }`, with the edge styles or `muted`. In `lines`, `progress: { done, total }` draws a bar before the text, in the room the line has left, and `right: true` moves that text and what follows to the right end. A `warn` card needs the user: opening its hub starts there.
- **`card` on a node, for `tree`:** only the first of its `lines` is used, as the second line of the box: a few words on what the node is, such as `+ new fn` in `ok`.
- **Links in an `around` map:** an edge with a `style` is a thick line in that color. One more edge between two nodes of the same hub links their cards on that hub's own map, with its `label` under the line, such as a conflict. A node belongs to the first edge that reaches it, so list the hubs' edges first. A `muted` card is fainter, for something that has not started.
- **Actions of a card:** `<CR>` runs the first one, and `a` lists them all, those with the same `section` under it as a heading. A `key` must be a letter or digit that `[keymaps.map]` doesn't use, except for its keys that do nothing on cards: those that answer a review, and `o`, the minimap.
- **Several maps in one `around` flow:** send them all at once, then only what changes. In a `card`:
  - `map`: the name of the map it is on. Without it, the outer map.
  - `place`: `{ column, row }`, counted from the card in the middle, which is `0, 0`. Negative is left and up, and 64 is the furthest. The card stays there whatever happens to the others. Without a place, or in one that is taken, it takes the free one nearest to the middle.
  - `opens`: the name of the map `<CR>` enters. Several cards can open the same one. A name with no cards opens nothing, and `<CR>` runs the first action.

  With any of these, the edges don't decide where cards go. Ids are unique in the whole flow, so something shown on two maps is two nodes. A card linked to the middle only through others has a column of its own, which is narrow when the map would not fit the screen with every column at least 24 cells wide, and selecting it on a map opened from another leaves only what it shares with the middle. A link with a style between two such or other cards goes round the cards and other links, also outside the outer ones: the outer map keeps a free lane around it. Such a link is left out when it would cross another card's, or only fits a long way round (`map_line_detour`), until the cursor is on a card it touches.
- **An open folder, in `around`:** a card with `border: "open-folder"` makes its `map`, or the outer one, a folder that fills the tab. The other cards of that map stand inside it in rows, in the order of `nodes`. Their `place` isn't used, and no line is drawn. The folder shows its `label`, title and `status`, not its `lines`. A second one on the same map is a plain card.
  - A card with `border: "heading"` is a line across the folder: `label`, title, the first of its `lines`, then `status`. A `progress` there is 12 columns wide.
  - `under: "<node id>"` puts a card under that heading. A card without it, or with an id that is no heading of that folder, comes before the headings.
  - The cursor goes on the folder or on a heading only when it has `actions`, `opens` or `waits`. Going in starts on the first that waits, else on the first card; send `active` to start elsewhere.
  - A card in it with `border: "folder"` that `opens` another open folder is a folder in a folder, such as a team in its project.
  - A heading can also be on the board or the timeline, with a `group` or a `stage`. With `opens` set to the map it is on, `<CR>` there goes to the first card under it that waits, or else the first. On its own map a card like that has nothing to enter, so `<CR>` runs its first action.
  - A folder grows out of the card with its id or, on another map, the one that `opens` its map.
  - On a board, a timeline or any other map, both borders are drawn as `none`. Ruvi 0.5.0 and older refuse a flow with either, so ask for a newer Ruvi in your manifest. They ignore `under`.
- **Several open folders, optional, in `around`:** `mapFolders: [id]` names `open-folder` cards that stay on the screen together, in order, such as the projects that are open. Each is on a `map` of its own, and one of them can be on the outer map. The one the user is in is open; the others show closed, as tabs over it or in a column beside it (`map_folders_layout`, the user's choice).
  - A closed one shows its title and `lines`. As a tab, it has the lines in one row, one after the other, up to the first run of text that has no room: put the short part first, such as `▲ 3` before ` need you`. In a column it has its `label` too. Its `status` shows only when it is open, in the `side` layout.
  - The cursor goes on such a folder also when it can do nothing else. Without an `active`, the user starts on the first node, which may be the folder itself: send the card to start on.
  - A map opened from a card inside one of them, such as a team, fills the tab, and the others come back on the way out.
  - An id that is no open folder is left out, and fewer than two show as if there were none. When the open one goes away, the user is on the outer map again: put there the folder that never does.
  - `ui/flow/update` replaces `mapFolders`. An older Ruvi ignores it and shows only the outer map.
- **From afar (`zo`)**, a card with a `place` keeps its title, the bar and first lines, and any line with a `warn` or `risk` text.
- **`status`** is on the top border of a card with one, else at the right end of its title.
- **A card's title** that doesn't fit goes on in the empty lines (`[]`) at the top of `lines`.
- **`summary`, for `around`:** the runs of text on the first line. `ui/flow/update` replaces it.
- **`back`, optional, for `around`:** `true` when there is something behind this map, such as another map it was opened from. `-` on the outer map then closes it, as `q` does, and the plugin gets `ui/flow/closed`; it shows what was behind. It is set on `ui/flow/open` only. An older Ruvi ignores it, and `q` still closes.
- **Where a card shows:** a review's flow only in that review's tab, any other flow in every tab but a map.
- **Keys of a card, in Normal mode:** `j`/`n`/`l`/`<Down>`/`<Right>` next, `k`/`p`/`h`/`<Up>`/`<Left>` previous (both in the order of `nodes`, whatever the edges say), `1`-`9` a branch, `m` the map, `q`/`<Esc>` close.
- **Limits:** 8 flows per plugin, 64 nodes and 128 edges (512 and 1024 in any other layout than `tree`, over all its maps), 8 actions (16 on a card) and 8 tags per node, 8 actions of a whole map, 12 filters, 12 columns, 12 stages, 32 `folders`, 32 `mapFolders`, 16 ids in `after`. Characters: title 80, body and typed text 512, action label, its hint, its section and group 48, edge label and tag 32, filter and count label 24, label of a column or stage 48, `mapName` 16. A card: 4 lines, 12 runs of text per line (and in `summary`) of up to 120 characters, label 24, name of a map 80, 8 texts in `detail` of up to 512.

### Reviews

`review/propose` shows edits as a diff in its own tab, which opens behind the current one: a message says so, and the user goes there when they want (`review/focus` takes them when they open it). The user accepts or rejects each change, and can edit the proposal first; nothing is written until they finish, and nothing at all while a file with accepted changes is no longer what it was at `review/propose`, or is read-only. In a project on GitHub, the user can send the accepted changes there as a pull request instead, and their files stay as they are. Otherwise, finishing writes every file with accepted changes, also the ones the user has open. If one has unsaved changes of the user, Ruvi asks first and saves them too. Only a buffer without a file, or with one outside those folders, is left for the user to save. Keys: `:help keys`, Plugin review. Paths must be in the project, the data directory or a tab the plugin opened. A change to Git's own files (anything in `.git`, or in a repository's data under another name) refuses the whole review with `-32010`, also by `buffer`. A change with `"delete": true` deletes a file: it has no `edits` or `buffer`, its path can't go through a link, and the file can't have unsaved changes. The user reads its old text and answers it like any change, and it goes to the trash only when they finish. A rename is a new file and a deletion. `layout` is the view it opens in. A `ui/flow/open` that points into a review doesn't move the user either. The plugin then gets `review/resolved`, and `review/undone` each time the user undoes or redoes what they accepted.

The proposed text on screen is the user's: `editor/edit` and `editor/stream/open` answer `-32010` on it. A plugin changes its proposal with `review/update`.

With `list`, the changes are texts to keep or leave out, such as notes, and not code. `list` is what one is called, in the singular and at most 24 characters (`"note"`). The lines the file has already are the headings, and the text added under each is one item: a file with `Note 1 of 2` and `Note 2 of 2`, with a note added under each. Ruvi shows plain text the user can edit, with no diff: each heading is a rule that says `✓ kept`, `✗ left out` or `not kept yet`, the first line under it is bold, and the keys are at the bottom. Leaving one out asks for no reason: `rejectionReasons` in `review/resolved` names each one left out by its line, with an empty `reason`. One that is neither kept nor left out isn't there, nor is any when the user quits. The user can edit or delete a heading too, and its text then waits for an answer again, so check what comes back. The file isn't left open once the review finishes, so you may delete it. An older Ruvi ignores `list` and shows a diff. It can't delete files or become a pull request. Its files are in your data directory and named by `path`: any other file needs a review with its diff, and so does one that is open by another name of the same file on disk.

### Pull requests of a review (`review-pull-request-api`)

In a project on GitHub, the user can send what they accepted as a pull request (`:help review-pull-request`). `review/propose` and `review/update` say what goes in it:

```json
"pullRequest": {
  "offer": true,
  "title": "Count words split by any space",
  "body": [
    { "text": "Tabs and line breaks count too." },
    { "text": "`count_words` uses `split_whitespace`.",
      "target": { "file": "src/lib.rs", "line": 2, "endLine": 4, "side": "new" } }
  ],
  "continues": { "branch": "ruvi/count-words", "commit": "…", "ticket": "…" }
}
```

- **All of it is optional.** `offer: false` never offers one, so the accepted code always goes to the user's files. Without `title` it is the review's, and the user can change it.
- **`body`:** parts in Markdown, with an empty line between them. A part whose `target` meets no accepted change is left out.
- **In `review/update`** it replaces what was said before, and `changes` can then be left out: files and answers stay.
- **`continues`:** adds this review to an earlier pull request. Send back the `branch`, `commit` and `ticket` of its last `review/resolved`. A ticket works only for the plugin, repository, branch and commit it was made for, and holds which text of each file was accepted, in all the reviews of the pull request. It grows with the number of files. Ruvi may still start a new branch, when that one was merged or its pull request was closed: keep what the next `review/resolved` says.
- **`base` of a change:** the user's files don't have the earlier code, so give the text the change starts from: the `text` of the last `review/resolved` for that file, as `"base": { "text": "…" }`. Any other text is refused with `-32012`. `"base": {}` means that there is no such file. It goes only by `path`, only with `continues`, and `edits` count in it. The review shows only what is new, and can't be written to the user's files.
- **A pull request in conflict:** with `continues`, leave `base` out of a file that an earlier review of it changed. The change then starts from the user's file, and says what the file becomes on the newest default branch: Ruvi merges that branch into the pull request's, with this text for the file. The user has to have pulled it. Do so for every file that doesn't fit: Ruvi refuses to send while another one doesn't.
- **`direct: true`** asks to send all of it before the user reads it, when they asked you for just the pull request. Check the code for secrets first: Ruvi doesn't. Send it when `title`, `body` and `changes` are final, since an update closes the way: one with `changes` and without `direct` takes it back, and any update makes the answer to an open question do nothing. Ruvi asks once for each review, and again only after a sending that failed. It only asks for a plugin in the user's `direct_pull_requests`, and never about files that can run by themselves (`:help direct-pull-request`). In every other case the review waits as always, and there is no error.

### Editor access

- **State:** `mode` is `normal`, `insert`, `command`, `select`, `visual`, `visual-line` or `visual-block`. `selection` is `[start, end]`, only in Visual modes.
- **Reading:** `lines` includes both ends. Every line ends in `\n`, except the buffer's last. An `end` past the buffer is cut; a `start` past it fails. A text too big for one message fails.
- **Positions:** the end of a line is the column before its break. A range ending at column 0 of the next line includes the break.
- **Editing:** all edits refer to `version` and must not overlap. They apply together, as one undo step, or not at all. 100000 per call at most.
- **Events:** `editor/subscribe` replaces the whole list. State events come at most once per screen update and carry no text: `TextChanged` (`buffer`, `version`), `CursorMoved` (`buffer`, `cursor`), `ModeChanged` (`mode`) and `SelectionChanged` (`buffer`, `selection` as `{ "mode", "start", "end" }`, absent when cleared).

### Reading the documentation (`plugin-help`)

A plugin can answer questions about Ruvi, such as "how do I open a terminal?". It needs `help-read`, which gives nothing else.

- `help/topics` — The pages of this version, in Markdown. They don't change while Ruvi runs, so ask once. They name the default keys
- `help/keys` — `keys` has the keys in effect, with the user's `[keymaps]` and those of plugins. `context` is the name `[keymaps]` uses. `off` has the defaults that no longer do what the pages say, and the built-in Vim keys the user turned off, with an empty `desc`. `commands` has what plugins added

No text from `config.toml` is sent, because it can hold paths and secrets. A key bound to `:e ~/notes.md` says only `:e`, and one with a description of the user's says what Ruvi calls its action.

### Marking lines (`plugin-diagnostics`)

`editor/diagnostics/set` replaces everything your plugin marked in one buffer; an empty list clears it. Another plugin's marks and the language server's stay.

- Ruvi shows them like other diagnostics: a sign, an underline for errors and warnings, `]d`, `[d` and the float. The message is drawn under the line it is about, wrapped to the window, in up to 6 lines. The theme and the user choose between plain text and a filled block (`diagnostic_style`).
- `source` is your plugin's name. You can't set it.
- Without `col`, the mark starts at the line's first non-blank; without `endCol`, it ends at the end of the line.
- With `version`, positions must be for the buffer as it is now, or the call fails like `editor/edit`.
- 1000 entries per call, 1000 characters of each message.
- The marks move with the text, and go when your plugin stops.

### Packages

- `status` uses the words of `:packages`.
- `packages/run` uses the same lock, checksums and rollback, and only installs what the catalogs and `config.toml` name.
- Ruvi asks (`y`/`n`) before a removal and before any change to a plugin. A no fails with `-32010`.
- It answers when the job ends, within 10 minutes. One runs at a time; another fails with `-32803`.
- 64 names per call, with letters, digits, `.`, `_` and `-`, 64 bytes each.

### Writing in real time

A stream writes text as it is generated, such as an AI answer:

1. `editor/stream/open` marks the place.
2. `editor/stream/write` adds text there. It needs no `version`, and still works while the user edits elsewhere.
3. `editor/stream/close` ends it. `"cancel": true` removes what it wrote.

Ruvi applies the text once per screen update, so you can send every token. All of it is one undo step, unless the user changes the buffer in between. A plugin has 16 open streams at most, and only writes to its own. A stream ends when its buffer closes or its plugin stops; the text stays, and a later write fails with `-32602`.
