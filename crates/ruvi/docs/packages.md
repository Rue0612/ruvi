# Packages (grammars, language servers and plugins)

Ruvi manages its own packages, like cargo manages crates: Tree-sitter
grammars (`:help grammars`) and language servers (`:help lsp`).

- **Declarative.** `config.toml` says what to keep installed:
  `[treesitter] ensure_installed` and `[servers] ensure_installed`, plus `[[plugin]]` entries for external plugins.
- **Locked.** Every install records its exact version in
  `~/.config/ruvi/packages.lock`: the git commit of a grammar, or the release
  of a server with the SHA-256 of each platform's download. Keep this file
  with your `config.toml`: on another machine Ruvi installs exactly the same
  versions. The file is generated; do not edit it by hand.
- **Atomic.** A package is downloaded, checked and built in a staging
  directory, and replaces the installed version only when it is complete.
  If anything fails (network, checksum, compiler), the installed version
  stays as it was and the error says what went wrong.
- **Undoable.** The version an install, update or removal replaced is kept
  in `.prev/` next to the packages. `--rollback-grammar` and
  `--rollback-server` swap it back; running them again redoes the change.
- **Safe to run twice.** Only one Ruvi changes packages at a time; another
  one waits (command line) or skips its background sync.

## Sync

After the first frame is drawn, Ruvi syncs in the background: it installs
what `ensure_installed` and `packages.lock` list but is missing or at another
version than the locked one. Startup never waits for it. A server listed in
`[servers] ensure_installed` that is already in `$PATH` (system package,
rustup, Mason) is used as is and not installed. Packages you installed and
did not list are left alone.

`ruvi --sync` does the same in the terminal and prints every change.

## Updating

The lockfile only changes when you ask. Each Ruvi release pins newer
versions in its catalog; `ruvi --update-grammar all` and
`ruvi --update-server all` move installed packages to them and rewrite
`packages.lock`.

## External plugins

Everything every editor user needs is built into Ruvi. A plugin is only for
an optional, external integration (an AI harness, for example). Plugins work
by **releases**, like crates in cargo. Declare one in `config.toml`:

```toml
[[plugin]]
name    = "harness"
url     = "https://github.com/someone/ruvi-harness"
version = "1.2"
```

- `version` is a semver requirement, written like in `Cargo.toml`: `"1.2"`
  means `^1.2` (any `1.x` from `1.2.0`), `"=1.2.3"` is exact, `">=1, <2"`
  works too. It is matched against the repository's release tags (`v1.2.3`
  or `1.2.3`). Pre-releases (`1.3.0-beta.1`) are never picked unless the
  requirement names one. Branches are not supported.
- Ruvi resolves the newest matching release once and records the release and
  its full commit hash in `packages.lock`. After that, `ruvi --sync` and
  startup install exactly the locked commit, so a new release never upgrades
  you by surprise.
- If the release tag was **moved** to another commit since it was locked,
  Ruvi refuses to install it and says so. Only `ruvi --update-plugin <name>`
  moves to the newest release that matches `version`, and rewrites the lock.
- No release tags? Use `rev = "<full 40-character commit hash>"` instead of
  `version` (not both). Short hashes, tags and branches are refused there.
- `url` is `https://...`, `ssh://...`, `git@host:path`, or an absolute path.
  `name` is letters, digits, `_` and `-`.
- Installing **only fetches the source** into
  `~/.local/share/ruvi/plugins/<name>/source/`. Ruvi builds nothing and runs
  nothing from a plugin, and git hooks are disabled. Running plugins comes
  with the plugin sandbox, which is not built yet; until then installed
  plugins are inert.
- The previous version is kept for `--rollback-plugin`. A plugin that is
  installed but no longer in `config.toml` is left alone until you run
  `ruvi --remove-plugin <name>`.
- Bad entries (no `version` or `rev`, both, an invalid requirement, a name
  used twice, no matching release) are reported with the entry and are not
  installed; the other packages still are.

## Commands

- `ruvi --sync` — Install what `config.toml` and `packages.lock` ask for
- `ruvi --install-grammar <LANG>` / `ruvi --install-server <SERVER>` — Install
  (the locked version if `packages.lock` has one)
- `ruvi --update-grammar <LANG|all>` / `ruvi --update-server <SERVER|all>` —
  Move to the catalog's pinned version
- `ruvi --remove-grammar <LANG>` / `ruvi --remove-server <SERVER>` — Remove
  (kept as the previous version)
- `ruvi --rollback-grammar <LANG>` / `ruvi --rollback-server <SERVER>` — Swap
  back to the previous version
- `ruvi --install-plugin <NAME|all>` / `--update-plugin` / `--remove-plugin`
  / `--rollback-plugin` — Same for `[[plugin]]` entries
- `ruvi --list-grammars` / `ruvi --list-servers` / `ruvi --list-plugins` —
  Show what is installed

## Files

- `~/.config/ruvi/packages.lock` — Exact installed versions (generated)
- `~/.local/share/ruvi/grammars/<lang>/` — Grammar packages
- `~/.local/share/ruvi/servers/<name>/` — Language servers
- `~/.local/share/ruvi/plugins/<name>/` — Plugin source and `installed.toml`
- `<packages dir>/.prev/<name>/` — The previous version of each package
