# 0014. Plugins ship prebuilt executables; Ruvi never builds one

Accepted, 2026-12-14

**Decision:**
- A compiled plugin publishes one executable per platform in each GitHub release, plus `SHA256SUMS`.
- Install fetches the source at the release commit, downloads the executable, checks its SHA-256 and records it in `packages.lock`. A locked hash wins over the release's file.
- There is no `run.build`. A `rev` pin installs only the source, for the plugin's developer.
- An asset is a single executable, plain or `.gz`.

**Why:** users need no compiler, nothing from a plugin runs on install, and a replaced asset is refused.

**Rejected:**
- Building on install in a sandbox: needs a compiler everywhere and a wider sandbox.
- Asking users to build by hand: easy to forget, and needs Rust.
- Tar or zip: an archive could overwrite files of the repository.
