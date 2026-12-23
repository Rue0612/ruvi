# Installing Ruvi

Every release ships a prebuilt executable per platform and two install
scripts (decision 0030). The scripts download the executable for your
platform, check its SHA-256 against the release's `SHA256SUMS`, and install
it into a user directory, with no `sudo` or administrator rights.

| Platform | Asset | Notes |
|---|---|---|
| Linux x86_64 | `ruvi-x86_64-linux.gz` | glibc 2.35 or newer |
| Linux aarch64 | `ruvi-aarch64-linux.gz` | glibc 2.35 or newer |
| macOS Apple silicon | `ruvi-aarch64-macos.gz` | less tested than Linux |
| macOS Intel | `ruvi-x86_64-macos.gz` | less tested than Linux |
| Windows x86_64 | `ruvi-x86_64-windows.exe.gz` | less tested than Linux |

Only Linux runs the full test suite in CI today; macOS and Windows builds
are checked with `ruvi --version` and `ruvi --help`. Windows on Arm is not
supported: the script refuses it rather than run the x86_64 build untested
under emulation.

## Linux and macOS

```sh
curl -fsSL https://github.com/Rue0612/ruvi/releases/latest/download/install.sh | sh
```

To read the script before running it:

```sh
curl -fsSLO https://github.com/Rue0612/ruvi/releases/latest/download/install.sh
less install.sh
sh install.sh
```

Flags (after `sh -s --` when piping, e.g. `| sh -s -- --version v0.3.0`):

- `--version vX.Y.Z` — Install this release instead of the latest
- `--dir DIR` — Install into `DIR` instead of `~/.local/bin`
- `--uninstall` — Remove the `ruvi` executable; config and data stay
- `--help` — Show the flags

## Windows

In PowerShell:

```powershell
irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1 | iex
```

With flags:

```powershell
& ([scriptblock]::Create((irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1))) -Version v0.3.0
```

- `-Version vX.Y.Z` — Install this release instead of the latest
- `-Dir DIR` — Install into `DIR` instead of `%LOCALAPPDATA%\Programs\ruvi\bin`
- `-Uninstall` — Remove `ruvi.exe`; config and data stay

## What the scripts do and do not do

- Re-running a script updates Ruvi in place, even while it is running.
- If the install directory is not on `PATH`, the script prints the exact
  line to add for your shell (fish, bash, zsh or PowerShell). It never edits
  shell startup files, `PATH` or the registry itself.
- They never write `config.toml`. Ruvi writes its shipped config on the
  first start when none exists (`:help config`).
- Grammar packages are still built on your machine and need a C compiler
  (`cc`, or MSVC on Windows; `:help grammars`).
- On a SHA-256 mismatch nothing is installed.
- On macOS and Windows, plugins (the home screen too) start only with
  `allow_unsandboxed = true` in their `[plugin.<name>]` table
  (`:help allow_unsandboxed`).

The checksum protects against a corrupt or truncated download. It comes from
the same release as the executable, so it does not protect against a
compromised release.

## Other ways

- From source, with a Rust toolchain: `cargo install --locked --path crates/ruvi`
  in a clone of the repository.
- Manually: download the asset and `SHA256SUMS` from the release page, check
  the hash, unpack with `gzip -d` and put the executable on your `PATH`.
