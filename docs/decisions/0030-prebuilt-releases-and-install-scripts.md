# 0030. Ruvi ships prebuilt executables and one-line install scripts

- Status: accepted
- Decided by: Rue, on merging this record

## Context
Today the only way to install Ruvi is `cargo install --path crates/ruvi`,
which needs a Rust toolchain and a clone. `release.yml` builds one asset,
`ruvi-linux-x86_64.tar.gz` (plus the bare `ruvi` and `SHA256SUMS.txt`), for
Linux x86_64 only, although the target platforms are Linux, macOS and
Windows (`ARCHITECTURE.md` §1).

Plugins already ship prebuilt executables per platform with a `SHA256SUMS`
file (decision 0014), and `ruvi-mcp`'s `release.yml` is the template for
that. Three facts make Ruvi itself differ from a plugin:

- **Ruvi loads grammars with `dlopen`.** `tree-sitter-loader` compiles a
  grammar's `parser.c` into a shared library and loads it at run time
  (`ARCHITECTURE.md` §1). A fully static musl executable cannot load
  shared libraries, so the static musl build that suits `ruvi-mcp` would
  break syntax highlighting for every language.
- **Ruvi already writes its shipped config.** On the first start with no
  `config.toml`, Ruvi writes `assets/default-config.toml` after Frame 1 and
  never replaces an existing file (`config/shipped.rs`, decision 0019).
- **Only Linux runs the tests.** CI compiles Ruvi on Windows
  (`cargo check`) and on macOS (daily, `macos.yml`), but runs the test
  suite and the cold-start gate on Linux only.

## Decision

### Release assets
- `release.yml` builds one executable per platform, after the full CI
  (`uses: ./.github/workflows/ci.yml`, as today), so a tag never ships an
  unverified commit:

  | Platform | Target | Runner |
  |---|---|---|
  | `x86_64-linux` | `x86_64-unknown-linux-gnu` | `ubuntu-22.04` |
  | `aarch64-linux` | `aarch64-unknown-linux-gnu` | `ubuntu-22.04-arm` |
  | `aarch64-macos` | `aarch64-apple-darwin` | `macos-latest` |
  | `x86_64-macos` | `x86_64-apple-darwin` | `macos-latest` (cross) |
  | `x86_64-windows` | `x86_64-pc-windows-msvc` | `windows-latest` |

- Linux builds use glibc (dynamic), built on the oldest supported Ubuntu
  runner so the executable runs on any distribution with glibc 2.35 or
  newer (Ubuntu 22.04, Debian 12, Fedora, Arch/CachyOS). Each build runs
  `ruvi --version` and `ruvi --help` where the runner can execute it.
- Assets follow decision 0014's naming: one gzipped executable named
  `ruvi-<platform>.gz` (`ruvi-x86_64-windows.exe.gz` on Windows), and one
  `SHA256SUMS` file listing them. The old names (`ruvi`,
  `ruvi-linux-x86_64.tar.gz`, `SHA256SUMS.txt`) are dropped; no release
  has promised them yet.
- A release is published only when every asset built. A failed job (for
  example a macOS runner that was never acquired) is re-run by hand; a
  release never goes out missing a platform, so the scripts below never
  meet a missing asset.
- A pull request that touches `release.yml`, the install scripts or
  `Cargo.lock` builds every asset without publishing, as in `ruvi-mcp`.

### Install scripts
- Two hand-written scripts in the repository, `install/install.sh` (Linux,
  macOS; POSIX `sh`) and `install/install.ps1` (Windows PowerShell 5.1 and
  PowerShell 7), are attached to every release. The documented one-liners
  fetch them from `https://github.com/Rue0612/ruvi/releases/latest/download/`.
- What they do, in order:
  1. Detect the platform (OS and CPU) and stop with a clear message on an
     unsupported one.
  2. Resolve the version: the latest release, or the one given with
     `--version vX.Y.Z` (`-Version` in PowerShell).
  3. Download that release's asset and its `SHA256SUMS`, check the asset's
     SHA-256 against the line with its exact name, and stop without
     installing anything on a mismatch or a missing line.
  4. Unpack and install the executable to a user directory, no `sudo` or
     administrator rights: `~/.local/bin` (Linux, macOS) and
     `%LOCALAPPDATA%\Programs\ruvi\bin` (Windows), or the directory given
     with `--dir` (`-Dir`). The new file replaces the old one atomically
     (write beside it, then rename), so re-running the script updates.
  5. If the directory is not on `PATH`, print the exact line to add for
     the user's shell (fish, bash, zsh, PowerShell). The scripts never edit
     shell startup files or the registry.
  6. Print `ruvi --version` from the installed file.
- `--uninstall` (`-Uninstall`) removes the executable only, and prints the
  config and data directories it left in place.
- The scripts do not write `config.toml`. Ruvi writes the shipped config on
  its first start, as it already does, so there is one source for the
  default config, kept in step with `config_version` (decision 0026).
- Every literal with a meaning (repository URL, install directories, asset
  prefix, checksum file name) is a named variable at the top of each script.
- Each script is tested in CI on its own OS runner against the assets the
  same run built, served from a local directory through a base-URL
  override that only the tests use, and is linted (`shellcheck` for `sh`,
  `PSScriptAnalyzer` for PowerShell, both already on GitHub's runner
  images; nothing is installed for them).
- `:help install` and the README document the one-liners, a "download,
  read, then run" variant, the flags, the glibc minimum, and that grammar
  packages still need a C compiler (`cc`, or MSVC on Windows).

### Later, as separate steps
- AUR `ruvi-bin`: a `PKGBUILD` that installs the release asset and checks
  its SHA-256. Rue publishes it with Rue's AUR account.
- Homebrew tap and Scoop bucket only on request; each needs its own repo.

Ruvi itself never calls a system package manager (`AGENTS.md` rule 8);
the scripts and packages install Ruvi, Ruvi does not install itself.

## Rationale
- **Same model as plugins and language servers.** The maintainer builds
  once in CI; users need no compiler, and the SHA-256 check is the same
  idea as decision 0014. Users of a platform get one command, no Rust.
- **glibc over static musl** because grammars are loaded with `dlopen`
  (Context). glibc also keeps the shipped Linux executable on the same
  target as the cold-start gate in CI; a musl build would have used
  musl's slower allocator on a target the gate never measures.
- **Hand-written scripts are small** (roughly 150 lines each), readable in
  one sitting, and follow this repository's rules: actions pinned by SHA,
  CI before publish, no tool installed by `curl | sh` inside CI.
- **No config written by the installer**, so the shipped config and its
  migrations stay in one place.
- **Windows and macOS ship now** with a smoke test only. Their full test
  runs are still to come; until then `:help install` marks both as less
  tested than Linux. Holding them back would leave those users with
  `cargo install` and no binary at all.

## Alternatives rejected
- **cargo-dist (`dist`)**: generates `install.sh`/`install.ps1`, Homebrew
  and MSI installers and its own `release.yml` from `Cargo.toml` metadata.
  It would save writing two scripts, but it generates `release.yml` and
  checks it for drift, so the CI-first gate and the per-OS script tests
  become custom edits to a generated file, each needing a `dist` setting
  to allow it. Its workflow installs `dist` itself with a downloaded
  script, and its own installers would replace ours, so the scripts we
  ship are no longer ones we can read in full in this repository. It is
  one more build tool to keep current, to replace about 300 lines.
  What would change this: needing MSI/pkg installers, code signing or
  self-update, which `dist` provides and the scripts would have to grow.
- **Static musl Linux build** (like `ruvi-mcp`): cannot load grammars
  (Context). Revisit only if grammars stop being shared libraries.
- **`cargo binstall` metadata**: only helps users who already have Rust
  and `cargo-binstall`, and needs the crate on crates.io, where Ruvi is not
  published. Cheap to add later if it is.
- **`ruvi --self-update`**: Ruvi already has the download and SHA-256 code
  for plugins, but replacing a running executable is fragile on Windows,
  and the scripts already update by re-running. YAGNI for now.
- **Installer writes `config.toml`**: duplicates what Ruvi does on first
  start and could write a stale `config_version`.
- **Installer edits `PATH` or shell startup files**: a silent change to the
  user's environment; printing the exact line keeps it explicit, like
  plugin config.
- **System directories (`/usr/local/bin`, `Program Files`)**: need `sudo`
  or administrator rights for a user-level tool; packages (AUR) own the
  system-wide install.

## Trust
`curl … | sh` runs code from the network. The scripts are attached to the
release they install, so a script never changes after publishing, and the
docs give the "download, read, then run" form for anyone who prefers it.
The SHA-256 check guards against a corrupt or truncated download; it does
not guard against a compromised release, since the sums come from the same
place. If that matters later, build provenance attestations
(`actions/attest-build-provenance`, checked with `gh attestation verify`)
or signed sums can be added without changing the asset layout.
