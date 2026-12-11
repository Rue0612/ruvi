# Packages (grammars and language servers)

Ruvi manages its own packages, like cargo manages crates: Tree-sitter
grammars (`:help grammars`) and language servers (`:help lsp`).

- **Declarative.** `config.toml` says what to keep installed:
  `[treesitter] ensure_installed` and `[servers] ensure_installed`.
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
rustup, Mason) is used as is and not installed. A server with no release
and no crate (`jsonls`) is never installed by Ruvi: it shows a warning with
the command for your package manager and uses the server once it is in
`$PATH`. Ruvi does not use npm and does not run `pacman`, `winget` or other
system package managers itself. Packages you installed and
did not list are left alone.

`ruvi --sync` does the same in the terminal and prints every change.

## Updating

The lockfile only changes when you ask. Each Ruvi release pins newer
versions in its catalog; `ruvi --update-grammar all` and
`ruvi --update-server all` move installed packages to them and rewrite
`packages.lock`.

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
- `ruvi --list-grammars` / `ruvi --list-servers` — Show what is installed

## Files

- `~/.config/ruvi/packages.lock` — Exact installed versions (generated)
- `~/.local/share/ruvi/grammars/<lang>/` — Grammar packages
- `~/.local/share/ruvi/servers/<name>/` — Language servers
- `<packages dir>/.prev/<name>/` — The previous version of each package
