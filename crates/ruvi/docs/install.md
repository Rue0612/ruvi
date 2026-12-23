# Installing Ruvi

The scripts download the executable for your platform, check its SHA-256 and install it for your user, with no administrator rights. Run them again to update, even while Ruvi is open.

| Platform | Asset | Notes |
|---|---|---|
| Linux x86_64 | `ruvi-x86_64-linux.gz` | glibc 2.35 or newer |
| Linux aarch64 | `ruvi-aarch64-linux.gz` | glibc 2.35 or newer |
| macOS Apple silicon | `ruvi-aarch64-macos.gz` | less tested |
| macOS Intel | `ruvi-x86_64-macos.gz` | less tested |
| Windows x86_64 | `ruvi-x86_64-windows.exe.gz` | less tested |

Windows on Arm is not supported.

## Linux and macOS

```sh
curl -fsSL https://github.com/Rue0612/ruvi/releases/latest/download/install.sh | sh
```

To read it first:

```sh
curl -fsSLO https://github.com/Rue0612/ruvi/releases/latest/download/install.sh
less install.sh
sh install.sh
```

Flags go after `sh -s --` in the first form (`| sh -s -- --version v0.3.0`):

- `--version vX.Y.Z` — This release instead of the latest
- `--dir DIR` — Instead of `~/.local/bin`
- `--uninstall` — Remove `ruvi`; config and data stay
- `--help` — Show the flags

## Windows

```powershell
irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1 | iex
```

With flags:

```powershell
& ([scriptblock]::Create((irm https://github.com/Rue0612/ruvi/releases/latest/download/install.ps1))) -Version v0.3.0
```

- `-Version vX.Y.Z` — This release instead of the latest
- `-Dir DIR` — Instead of `%LOCALAPPDATA%\Programs\ruvi\bin`
- `-Uninstall` — Remove `ruvi.exe`; config and data stay

## Good to know

- If the folder isn't on `PATH`, the script prints the line to add. It never edits `PATH`, shell files, the registry or `config.toml`.
- The checksum catches a broken download, not a compromised release.
- If the checksum doesn't match, nothing is installed.
- On macOS and Windows, plugins, the home screen too, start only with `allow_unsandboxed = true` in their table (`:help allow_unsandboxed`).
- Grammars are built on your machine and need a C compiler (`cc`, or MSVC on Windows).

## Other ways

- From a clone: `cargo install --locked --path crates/ruvi`
- By hand: download the asset and `SHA256SUMS`, check the hash, unpack with `gzip -d` and put it on your `PATH`
