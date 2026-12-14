# 0014. Plugins ship prebuilt executables; Ruvi never builds a plugin

- Status: accepted
- Decided by: Rue, 2026-12-14

## Context
The docs disagreed on installing a compiled plugin: `plugin-api.md` said a
`run.build` step ran after install "inside the same sandbox", while
`packages.md` said install only fetches the source, and the code never ran
`run.build`. So users had to run `cargo build` by hand in the installed
source (the `ruvi-mcp` README asked for it). Building on install would also
not fit the plugin sandbox as it is: the source is read-only there and there
is no network, while cargo writes `target/`, keeps a cache and downloads
crates. Building runs the plugin's `build.rs` and proc-macros, so it would
have needed a new, wider sandbox and a compiler on every user's machine.

## Decision
- A compiled plugin publishes one executable per platform in each GitHub
  release (assets named in `[release] assets` of `ruvi-plugin.toml`), plus a
  `SHA256SUMS` file, the same way language servers are installed from
  official prebuilt releases.
- Install fetches the source at the release's commit (for the manifest and
  any data files), downloads the asset for the current platform, checks its
  SHA-256 and puts it at the path `run.command` names. The hash comes from
  `packages.lock` (`binaries`, one per platform) when the lock has one for
  that commit, otherwise from the release's `SHA256SUMS`, and is then
  recorded in the lock.
- `run.build` is removed from the manifest. Ruvi never builds a plugin. A
  `rev` pin has no release, so it installs the source only: that is the
  developer path, where the plugin's author builds it themselves.
- Assets are a single executable, plain or `.gz`. No tar or zip, so nothing
  can unpack over the repository's files.

## Rationale
- The maintainer builds once in CI, so users need no compiler and no build
  step runs on their machine. This is the rule Ruvi already follows for
  language servers (official binaries).
- Security is about the same: building runs plugin code just as running the
  binary does, and the binary still runs in the plugin sandbox. Pinning the
  hash in `packages.lock` keeps installs reproducible across machines and
  refuses an asset replaced after it was locked.
- No new sandbox profile, network grant or cache directory is needed.

## Alternatives rejected
- Build on install in a dedicated build sandbox (source writable, a cargo
  cache per plugin, toolchains read-only, network on): needs a compiler on
  every machine and a wider sandbox for code that runs before the user ever
  uses the plugin.
- Keep fetch-only and ask users to build by hand: easy to forget after each
  update, and every user needs a Rust toolchain.
- Tar or zip assets: more files to place, and an archive could overwrite
  files of the repository. A single executable covers today's plugins.
