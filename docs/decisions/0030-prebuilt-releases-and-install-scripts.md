# 0030. Prebuilt executables and one-line install scripts

Accepted, 2026-12-19. Only Linux for now: 0080.

**Decision, releases:**
- `release.yml` builds `ruvi-<platform>.gz` for Linux and macOS (x86_64 and aarch64) and Windows (x86_64), plus one `SHA256SUMS`, after the full CI.
- Linux builds use glibc 2.35 or newer.
- A release goes out only when every platform built. A PR that touches the release setup builds everything without publishing.

**Decision, scripts:** `install/install.sh` and `install/install.ps1` are attached to every release.
- They find the platform, download the asset, check its SHA-256, and stop on a mismatch.
- They install to a user directory with no administrator rights and replace the file atomically, so running them again updates.
- They print the `PATH` line to add. They never edit shell files, the registry or `config.toml`.
- `--uninstall` removes only the executable.
- CI tests and lints each script on its own system.

**Later:** AUR `ruvi-bin`. Homebrew and Scoop only on request.

**Why:** users need no Rust. Grammars load with `dlopen`, which a static musl build can't do. The scripts are short enough to read in full.

**Rejected:**
- cargo-dist: owns `release.yml`, installs itself with a downloaded script, and replaces our scripts. Reconsider for MSI, signing or self-update.
- A static musl build: can't load grammars.
- `cargo binstall`: needs Rust and crates.io.
- `ruvi --self-update`: fragile on Windows, and the scripts already update.
- Writing `config.toml` or `PATH`, or system directories: duplicated work, silent changes, or administrator rights.

**Trust:** the checksum catches a broken download, not a compromised release. For that, each executable has a build provenance attestation: `gh attestation verify <asset> --repo Rue0612/ruvi`.
