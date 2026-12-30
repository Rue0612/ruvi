# 0083. Grammars come compiled, with their hashes inside Ruvi

Accepted, 2026-12-28. Does what 0062 left for later.

**Status, 2026-12-30:** on hold until other people use Ruvi (`T7.7`). `ruvi-grammars` has published nothing and `prebuilt.toml` is empty, so Ruvi compiles every grammar on the user's machine. The code that installs compiled ones stays.

**Decision:**
- GitHub builds the catalog's grammars in a repository of its own, `ruvi-grammars`, with `scripts/pack-grammars.sh` of this one. Each archive has the compiled parser, its queries and the license of each repository they come from; without one, nothing is packed.
- `prebuilt.toml`, inside Ruvi, has the address and the SHA-256 of each archive. It changes only in a reviewed pull request. `packages.lock` keeps both with the version.
- A wrong hash is an error. Ruvi doesn't compile instead.
- With no archive for the platform or the commit, or for the user's own catalog entry, Ruvi compiles as before.
- The build gives the same bytes every time with the same compiler, so a pull request that changes the hashes can be checked by building again.
- Linux x86_64 first. The list has a place for each platform.

**Why:** no C compiler, no `git` and a smaller download. A grammar runs inside the editor, so the hash has to come from somewhere safer than the place that has the file: Ruvi's own code.

**Rejected:**
- A signature checked by Ruvi: it needs a key to guard, and whoever has the key can replace a file without a review. GitHub's attestation of each archive is extra, for people who check by hand.
- A checksum file next to the archives: whoever changes one changes the other.
- Archives in Ruvi's own releases: the install script takes the newest release, and the job that publishes grammars could write to Ruvi's repository.
- WASM, as in Zed's extensions: it contains a bad parser, but adds a 20 to 30 MB runtime.

**Cost:** the hash proves that the file is the one we built, not that a grammar's author is honest; that is as before. A Ruvi older than this one can't read a lock, or a grammar, that records an archive.
