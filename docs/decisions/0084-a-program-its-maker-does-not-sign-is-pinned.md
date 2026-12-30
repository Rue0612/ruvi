# 0084. A program its maker doesn't sign is pinned by the sidecar

Accepted, 2026-12-28. Adds to [0058](./0058-the-newest-program-its-maker-signed.md).

**Decision:**
- A `[program]` without a maker's key names one `version` and, for each platform, the archive's address, its SHA-256 and the executable inside.
- Ruvi downloads the archive, checks that SHA-256, and takes only that one file out of it. When a check fails, the installed version stays.
- The installed program follows the sidecar's release, also back to an older version.
- A `[program]` is signed or pinned, never both.

**Why:** some makers, such as Google for Antigravity, sign nothing. A hash that comes with the sidecar's release was chosen by whoever made that release, and the site that serves the file can't change it. The cost is that a new version of the program waits for a new release of the sidecar.

**Rejected:**
- The newest version, checked against the maker's list of hashes: the list comes from the same site as the file, so it proves nothing about who made it.
- The user installs it: the sidecar no longer works with only a few lines of config.
